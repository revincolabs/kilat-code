// The app's Connection (handshake, encrypted frames, rekey, requests, size,
// reconnect, bye) against remote/dev/mock-server.mjs, whose crypto is Node's
// own: two independent implementations of PROTOCOL.md. Run: pnpm test:remote
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, type ChildProcess } from "node:child_process";
import { fileURLToPath } from "node:url";
import { Connection, type ConnInfo } from "../src/lib/connection.ts";
import { parsePairLink } from "../src/lib/pairing.ts";
import { unb64 } from "../src/lib/crypto.ts";

const PORT = 47000 + Math.floor(Math.random() * 900);
const BASE = `http://127.0.0.1:${PORT}`;
let server: ChildProcess;

before(async () => {
  const script = fileURLToPath(new URL("../dev/mock-server.mjs", import.meta.url));
  server = spawn(process.execPath, [script, "--port", String(PORT), "--name", "testbox"], { stdio: ["ignore", "pipe", "inherit"] });
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("mock didn't start")), 10_000);
    server.stdout!.on("data", (d: Buffer) => {
      if (d.toString().includes("Kilat Remote mock")) {
        clearTimeout(timer);
        resolve();
      }
    });
  });
});

const open: Harness[] = [];

after(() => {
  for (const h of open) h.conn.stop();
  server?.kill();
});

const get = async (path: string) => (await fetch(BASE + path)).json();

interface Harness {
  conn: Connection;
  key: string;
  infos: ConnInfo[];
  msgs: any[];
  notes: string[];
  until<T>(f: () => T | undefined | false, ms?: number): Promise<T>;
}

async function pair(): Promise<{ dev: string; key: string }> {
  const { local } = await get("/debug/pair");
  const p = parsePairLink(local)!;
  assert.ok(p, "pair link parses");
  return { dev: p.dev, key: p.key };
}

function connect(dev: string, key: string, opts: { storeOk?: boolean } = {}): Harness {
  const h: Harness = {
    key,
    infos: [],
    msgs: [],
    notes: [],
    conn: null as unknown as Connection,
    async until(f, ms = 5000) {
      const end = Date.now() + ms;
      for (;;) {
        const v = f();
        if (v) return v as never;
        if (Date.now() > end) throw new Error("timed out waiting");
        await new Promise((r) => setTimeout(r, 25));
      }
    },
  };
  h.conn = new Connection({
    dev,
    key: () => unb64(h.key),
    targets: () => [
      // the first address is dead: the race must still find the live one
      { host: "127.0.0.2", url: `ws://127.0.0.1:1/ws` },
      { host: "127.0.0.1", url: `ws://127.0.0.1:${PORT}/ws` },
    ],
    deviceName: "Test · Node",
    client: "web",
    onInfo: (i) => h.infos.push(i),
    onMessage: (m) => h.msgs.push(m),
    onRekey: (k) => {
      if (opts.storeOk === false) return false;
      h.key = k;
      h.notes.push("rekey");
      return true;
    },
    onHost: () => {},
  });
  open.push(h);
  h.conn.start();
  return h;
}

test("pairs, rotates the key, then works with the new key only", async () => {
  const { dev, key } = await pair();
  const h = connect(dev, key);
  await h.until(() => h.conn.online);
  const welcome = h.msgs.find((m) => m.t === "welcome");
  assert.equal(welcome.name, "testbox");
  assert.ok(welcome.rekey, "first handshake rotates the key");
  assert.equal(unb64(welcome.rekey).length, 32);
  assert.equal(h.key, welcome.rekey, "stored right away");
  const state = await h.until(() => h.msgs.find((m) => m.t === "state"));
  assert.ok(state.threads.length >= 6 && state.projects.length === 2);
  assert.deepEqual(await h.conn.request({ t: "ping" }), {});
  await new Promise((r) => setTimeout(r, 200)); // let `rekeyed` arrive
  h.conn.stop();

  // the old key (a photo of the QR code) no longer works
  const old = connect(dev, key);
  const failed = await old.until(() => old.infos.find((i) => i.status === "failed"));
  assert.equal(failed.code, "bad_auth");
  old.conn.stop();

  // the new key does, without another rotation
  const again = connect(dev, h.key);
  await again.until(() => again.conn.online);
  assert.equal(again.msgs.find((m) => m.t === "welcome").rekey, null);
  again.conn.stop();
});

test("a rekey that couldn't be stored is offered again", async () => {
  const { dev, key } = await pair();
  const h = connect(dev, key, { storeOk: false });
  await h.until(() => h.conn.online);
  const first = h.msgs.find((m) => m.t === "welcome").rekey;
  assert.ok(first);
  h.conn.stop();
  const h2 = connect(dev, key); // still the old key: accepted, same rekey again
  await h2.until(() => h2.conn.online);
  assert.equal(h2.msgs.find((m) => m.t === "welcome").rekey, first);
  h2.conn.stop();
});

test("unknown device is fatal", async () => {
  const h = connect("00000000000000ff", "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
  const failed = await h.until(() => h.infos.find((i) => i.status === "failed"));
  assert.equal(failed.code, "unknown_device");
  h.conn.stop();
});

test("attach replays, input echoes, size arrives, start/stop answer", async () => {
  const { dev, key } = await pair();
  const h = connect(dev, key);
  await h.until(() => h.conn.online);
  const info = await h.conn.request<{ live: boolean; cols: number; rows: number }>({ t: "attach", th: "t-ready" });
  assert.equal(info.live, true);
  assert.ok(info.cols > 0 && info.rows > 0);
  const replay = h.msgs.filter((m) => m.t === "term" && m.th === "t-ready");
  assert.equal(replay[0].ev.type, "reset");
  assert.match(replay[1].ev.data, /pricing cards/);

  // the phone's size, then the desktop takes its size back
  assert.ok(h.conn.note({ t: "resize", th: "t-ready", cols: 48, rows: 30 }));
  await new Promise((r) => setTimeout(r, 100));
  await get("/debug/size?th=t-ready&cols=132&rows=38");
  const size = await h.until(() => h.msgs.find((m) => m.t === "size"));
  assert.deepEqual([size.th, size.cols, size.rows], ["t-ready", 132, 38]);

  const seen = h.msgs.length;
  h.conn.note({ t: "input", th: "t-ready", data: "hello" });
  const echoed = () =>
    h.msgs
      .slice(seen)
      .filter((m) => m.t === "term" && m.ev.type === "data")
      .map((m) => m.ev.data)
      .join("");
  await h.until(() => echoed().includes("hello"));

  await assert.rejects(h.conn.request({ t: "start", th: "t-ready", cols: 48, rows: 30 }), /already running/);
  await h.conn.request({ t: "stop", th: "t-ready" });
  await h.until(() => h.msgs.some((m) => m.t === "term" && m.ev.type === "exit"));
  await h.until(() => h.msgs.some((m) => m.t === "thread" && m.thread.id === "t-ready" && m.thread.status === "off"));
  await h.conn.request({ t: "start", th: "t-ready", cols: 48, rows: 30 }, 5000);
  await assert.rejects(h.conn.request({ t: "attach", th: "nope" }), /not found/i);
  h.conn.stop();
});

test("reconnects after the connection drops", async () => {
  const { dev, key } = await pair();
  const h = connect(dev, key);
  await h.until(() => h.conn.online);
  const mark = h.infos.length;
  await get("/debug/drop");
  await h.until(() => h.infos.slice(mark).some((i) => i.status === "retrying"));
  await h.until(() => h.infos.slice(mark).some((i) => i.status === "online"), 8000);
  assert.equal(h.infos.at(-1)!.wasOnline, true);
  h.conn.stop();
});

test("bye revoked is fatal", async () => {
  const { dev, key } = await pair();
  const h = connect(dev, key);
  await h.until(() => h.conn.online);
  await get("/debug/bye?reason=revoked");
  const failed = await h.until(() => h.infos.find((i) => i.status === "failed"));
  assert.equal(failed.code, "revoked");
  h.conn.stop();
});
