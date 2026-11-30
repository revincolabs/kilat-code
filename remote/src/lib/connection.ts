// One connection to one paired computer: reach it (racing its addresses),
// the handshake (PROTOCOL §3), encrypted messages (§4–5), app-level pings,
// and reconnecting with backoff.
import { authMac, b64, FrameCipher, randomBytes, sameBytes, sessionKeys, unb64 } from "./crypto.ts";
import { openSocket, type Sock } from "./transport.ts";
import type { ClientNote, ClientReq, ServerMsg } from "./types.ts";

/**
 * idle: not started · connecting · online · retrying: waiting before the next
 * try · failed: this phone must be paired again (no more tries)
 */
export type ConnStatus = "idle" | "connecting" | "online" | "retrying" | "failed";

/**
 * Why the last try failed: unreachable · busy · disabled (remote control was
 * turned off) · wrong_computer (another machine answered) · lost · timeout ·
 * and, with status "failed": unknown_device · bad_auth · expired · revoked · proto
 */
export type ConnCode = string;

export interface ConnInfo {
  status: ConnStatus;
  code: ConnCode | null;
  /** the connection was up before (shown as "reconnecting") */
  wasOnline: boolean;
  /** when the next try starts (status "retrying"), null while the page is hidden */
  retryAt: number | null;
  host: string | null;
}

export interface Target {
  host: string;
  url: string;
}

export interface ConnHooks {
  dev: string;
  /** the device key right now (it changes with `rekey`) */
  key(): Uint8Array;
  /** where to try, best first */
  targets(): Target[];
  deviceName: string;
  client: "android" | "ios" | "web";
  onInfo(info: ConnInfo): void;
  onMessage(m: ServerMsg): void;
  /**
   * `welcome.rekey`: save it before anything else. True when it is stored for
   * good; the connection then sends `rekeyed` (sent again whenever a welcome
   * repeats the rekey, which happens until the computer got `rekeyed`).
   */
  onRekey(key: string): boolean;
  onHost(host: string): void;
}

const FATAL = new Set(["unknown_device", "bad_auth", "expired", "revoked", "proto"]);
const BACKOFF = [500, 1000, 2000, 4000, 8000, 15000];
const PING_EVERY = 25_000;
const PING_TIMEOUT = 10_000;
const OPEN_TIMEOUT = 6_000;
const STAGGER = 450;

class ConnError extends Error {
  code: string;
  constructor(code: string) {
    super(code);
    this.code = code;
  }
}

/** Frames of one socket, read one at a time during the handshake, then handed over. */
class Pipe {
  private queue: string[] = [];
  private waiter: ((v: string | Error) => void) | null = null;
  private ended: string | null = null;
  handler: ((text: string) => void) | null = null;
  onEnd: ((why: string) => void) | null = null;

  push(text: string) {
    if (this.handler) this.handler(text);
    else if (this.waiter) {
      const w = this.waiter;
      this.waiter = null;
      w(text);
    } else this.queue.push(text);
  }

  end(why: string) {
    this.ended = why;
    if (this.onEnd) this.onEnd(why);
    else if (this.waiter) {
      const w = this.waiter;
      this.waiter = null;
      w(new ConnError("lost"));
    }
  }

  next(timeoutMs: number): Promise<string> {
    const q = this.queue.shift();
    if (q !== undefined) return Promise.resolve(q);
    if (this.ended) return Promise.reject(new ConnError("lost"));
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiter = null;
        reject(new ConnError("timeout"));
      }, timeoutMs);
      this.waiter = (v) => {
        clearTimeout(timer);
        if (v instanceof Error) reject(v);
        else resolve(v);
      };
    });
  }

  /** after the handshake: deliver the rest (and what is queued) to `handler` */
  handOver(handler: (text: string) => void, onEnd: (why: string) => void) {
    this.handler = handler;
    this.onEnd = onEnd;
    for (const t of this.queue.splice(0)) handler(t);
    if (this.ended) onEnd(this.ended);
  }
}

function parse(text: string): Record<string, unknown> {
  const v = JSON.parse(text);
  if (!v || typeof v !== "object") throw new ConnError("proto");
  return v;
}

export class Connection {
  info: ConnInfo = { status: "idle", code: null, wasOnline: false, retryAt: null, host: null };
  private hooks: ConnHooks;
  private sock: Sock | null = null;
  private tx: FrameCipher | null = null;
  private rx: FrameCipher | null = null;
  /** bumps on every new try: events of older sockets are ignored */
  private gen = 0;
  private nextId = 1;
  private pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> }>();
  private attempt = 0;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private pingTimer: ReturnType<typeof setInterval> | undefined;
  private running = false;

  constructor(hooks: ConnHooks) {
    this.hooks = hooks;
  }

  private set(patch: Partial<ConnInfo>) {
    this.info = { ...this.info, ...patch };
    this.hooks.onInfo(this.info);
  }

  get online() {
    return this.info.status === "online";
  }

  start() {
    if (this.running) return;
    this.running = true;
    this.attempt = 0;
    void this.connect();
  }

  stop() {
    this.running = false;
    this.gen++;
    clearTimeout(this.retryTimer);
    this.drop("stopped");
    this.set({ status: "idle", retryAt: null });
  }

  /** The page became visible or the network came back: check now. */
  nudge() {
    if (!this.running || this.info.status === "failed" || this.info.status === "connecting") return;
    if (this.info.status === "online") {
      const gen = this.gen;
      this.request({ t: "ping" }, 4000).catch(() => {
        if (gen === this.gen && this.running) this.reconnect("lost");
      });
    } else {
      this.attempt = Math.min(this.attempt, 1);
      void this.connect();
    }
  }

  /** Drop the current socket and connect again right away. */
  reconnect(code: ConnCode = "lost") {
    if (!this.running) return;
    this.drop(code);
    this.set({ code });
    void this.connect();
  }

  /** A request with an answer (`res`). Rejects with the desktop's error message. */
  request<T = unknown>(msg: ClientReq, timeoutMs = 20_000): Promise<T> {
    if (!this.online || !this.sock || !this.tx) return Promise.reject(new Error("offline"));
    const id = this.nextId++;
    const frame = this.tx.seal(JSON.stringify({ ...msg, id }));
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error("timeout"));
      }, timeoutMs);
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      this.sock!.send(frame);
    });
  }

  /** A message without an answer. False when offline. */
  note(msg: ClientNote): boolean {
    if (!this.online || !this.sock || !this.tx) return false;
    this.sock.send(this.tx.seal(JSON.stringify(msg)));
    return true;
  }

  // ------------------------------------------------------------ internals

  private drop(why: string) {
    clearInterval(this.pingTimer);
    this.sock?.close();
    this.sock = null;
    this.tx = null;
    this.rx = null;
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new Error(why === "stopped" ? "offline" : "disconnected"));
    }
    this.pending.clear();
  }

  private async connect() {
    if (!this.running) return;
    clearTimeout(this.retryTimer);
    this.drop("retry");
    const gen = ++this.gen;
    this.set({ status: "connecting", retryAt: null });
    try {
      const { sock, pipe, hello, host } = await this.reach(gen);
      if (gen !== this.gen) {
        sock.close();
        return;
      }
      await this.handshake(gen, sock, pipe, hello, host);
    } catch (e) {
      if (gen !== this.gen) return;
      this.failed(e instanceof ConnError ? e.code : "unreachable");
    }
  }

  /** Tries every address (the best one first, the others a moment later); the first to say hello wins. */
  private reach(gen: number): Promise<{ sock: Sock; pipe: Pipe; hello: string; host: string }> {
    const targets = this.hooks.targets();
    return new Promise((resolve, reject) => {
      if (!targets.length) return reject(new ConnError("unreachable"));
      let settled = false;
      let failures = 0;
      let lastCode = "unreachable";
      const socks = new Set<Sock>();
      const timers: ReturnType<typeof setTimeout>[] = [];
      const lose = (code: string) => {
        if (code !== "lost" && code !== "timeout") lastCode = code;
        if (++failures === targets.length && !settled) {
          settled = true;
          reject(new ConnError(lastCode));
        }
      };
      targets.forEach((t, i) => {
        timers.push(
          setTimeout(async () => {
            if (settled || gen !== this.gen) return lose("lost");
            const pipe = new Pipe();
            let sock: Sock;
            try {
              sock = await openSocket(t.url, { onText: (x) => pipe.push(x), onClose: (why) => pipe.end(why) }, OPEN_TIMEOUT);
            } catch {
              return lose("unreachable");
            }
            if (settled || gen !== this.gen) {
              sock.close();
              return lose("lost");
            }
            socks.add(sock);
            try {
              const hello = await pipe.next(OPEN_TIMEOUT);
              if (settled || gen !== this.gen) throw new ConnError("lost");
              settled = true;
              for (const s of socks) if (s !== sock) s.close();
              timers.forEach(clearTimeout);
              resolve({ sock, pipe, hello, host: t.host });
            } catch (e) {
              sock.close();
              socks.delete(sock);
              lose(e instanceof ConnError ? e.code : "unreachable");
            }
          }, i === 0 ? 0 : STAGGER * i),
        );
      });
    });
  }

  private async handshake(gen: number, sock: Sock, pipe: Pipe, helloText: string, host: string) {
    let hello: Record<string, unknown>;
    try {
      hello = parse(helloText);
    } catch {
      sock.close();
      throw new ConnError("wrong_computer");
    }
    if (hello.t === "err") {
      sock.close();
      throw new ConnError(String(hello.code ?? "busy"));
    }
    if (hello.t !== "hello" || typeof hello.ns !== "string") {
      sock.close();
      throw new ConnError("wrong_computer");
    }
    if (hello.proto !== 1) {
      sock.close();
      throw new ConnError("proto");
    }
    const ns = unb64(hello.ns);
    const key = this.hooks.key();
    const nc = randomBytes(32);
    sock.send(
      JSON.stringify({
        t: "auth",
        dev: this.hooks.dev,
        nc: b64(nc),
        mac: b64(authMac(key, "c", ns, nc)),
        name: this.hooks.deviceName,
        client: this.hooks.client,
      }),
    );
    let ok: Record<string, unknown>;
    try {
      ok = parse(await pipe.next(10_000));
    } catch (e) {
      sock.close();
      throw e instanceof ConnError ? e : new ConnError("wrong_computer");
    }
    if (ok.t === "err") {
      sock.close();
      throw new ConnError(String(ok.code ?? "bad_auth"));
    }
    // the computer proves it holds the same key
    if (ok.t !== "ok" || typeof ok.mac !== "string" || !sameBytes(unb64(ok.mac), authMac(key, "s", ns, nc))) {
      sock.close();
      throw new ConnError("wrong_computer");
    }
    if (gen !== this.gen) {
      sock.close();
      return;
    }
    const { kc, ks } = sessionKeys(key, ns, nc);
    this.sock = sock;
    this.tx = new FrameCipher(kc);
    this.rx = new FrameCipher(ks);
    // the first encrypted frame must be `welcome`
    const welcomeTimer = setTimeout(() => {
      if (gen === this.gen && !this.online) {
        this.drop("timeout");
        this.failed("timeout");
      }
    }, 10_000);
    pipe.handOver(
      (text) => this.onFrame(gen, text, host, welcomeTimer),
      () => {
        if (gen !== this.gen) return;
        clearTimeout(welcomeTimer);
        this.drop("lost");
        this.failed("lost");
      },
    );
  }

  private onFrame(gen: number, frame: string, host: string, welcomeTimer: ReturnType<typeof setTimeout>) {
    if (gen !== this.gen || !this.rx) return;
    let msg: ServerMsg;
    try {
      msg = parse(this.rx.open(frame)) as unknown as ServerMsg;
    } catch {
      // tampered, replayed or out of order: never trust this socket again
      this.drop("lost");
      this.failed("lost");
      return;
    }
    if (!this.online) {
      if (msg.t !== "welcome") return;
      clearTimeout(welcomeTimer);
      // the new key is stored first; if that fails the computer keeps the old one valid
      const stored = msg.rekey ? this.hooks.onRekey(msg.rekey) : false;
      this.attempt = 0;
      this.set({ status: "online", code: null, wasOnline: true, retryAt: null, host });
      if (stored) this.note({ t: "rekeyed" });
      this.hooks.onHost(host);
      this.startPing(gen);
      this.hooks.onMessage(msg);
      return;
    }
    if (msg.t === "res") {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      clearTimeout(p.timer);
      if (msg.ok) p.resolve(msg.data);
      else p.reject(new Error(msg.error || "error"));
      return;
    }
    if (msg.t === "bye") {
      this.drop("bye");
      this.failed(msg.reason === "revoked" ? "revoked" : "disabled");
      return;
    }
    this.hooks.onMessage(msg);
  }

  private startPing(gen: number) {
    clearInterval(this.pingTimer);
    this.pingTimer = setInterval(() => {
      if (gen !== this.gen) return;
      this.request({ t: "ping" }, PING_TIMEOUT).catch((e: Error) => {
        if (gen === this.gen && this.running && e.message === "timeout") this.reconnect("lost");
      });
    }, PING_EVERY);
  }

  private failed(code: string) {
    clearInterval(this.pingTimer);
    if (!this.running) return;
    if (FATAL.has(code)) {
      this.set({ status: "failed", code, retryAt: null });
      return;
    }
    const delay = code === "disabled" ? 15_000 : BACKOFF[Math.min(this.attempt, BACKOFF.length - 1)];
    this.attempt++;
    if (typeof document !== "undefined" && document.hidden) {
      // nothing to show while hidden: try again when the page comes back (nudge)
      this.set({ status: "retrying", code, retryAt: null });
      return;
    }
    this.set({ status: "retrying", code, retryAt: Date.now() + delay });
    const gen = this.gen;
    this.retryTimer = setTimeout(() => {
      if (gen === this.gen) void this.connect();
    }, delay);
  }
}
