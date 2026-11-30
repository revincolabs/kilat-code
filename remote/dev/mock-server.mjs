#!/usr/bin/env node
// Kilat Remote dev mock: the desktop's side of remote/PROTOCOL.md with a fake
// computer (2 projects, threads in every status, fake agent terminals that
// stream ANSI output and echo input). Serves dist/remote like the desktop.
// No dependencies: Node 22's crypto (an implementation independent of the
// app's @noble code) and a minimal RFC 6455 WebSocket server.
//
//   pnpm build:remote && node remote/dev/mock-server.mjs [--port 47420] [--name laptop] [--lang en|id]
//
// Open the printed pair URL on a phone (same Wi-Fi) or in a browser.
// With `pnpm dev:remote` (port 1421) open the printed dev URL instead.
//
// Debug endpoints (GET): /debug/pair (new pairing link), /debug/drop (cut every
// socket), /debug/bye?reason=revoked|disabled, /debug/limit?th=<id>,
// /debug/alert?th=<id>&kind=done|attention|limited|error,
// /debug/size?th=<id>&cols=132&rows=38 (the desktop view takes its size back:
// attached phones get `size`), /debug/state.
// --desktop-size-every <s> does the /debug/size step on a timer.

import http from "node:http";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

// ------------------------------------------------------------------ options

const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] ? args[i + 1] : def;
};
const PORT = Number(opt("port", process.env.PORT ?? 47420));
const NAME = opt("name", os.hostname());
const LANG = opt("lang", "en");
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../dist/remote");
const VERSION = "0.3.0";
const OS = process.platform === "win32" ? "windows" : process.platform === "darwin" ? "macos" : "linux";

const tr = (en, id) => (LANG === "id" ? id : en);
const now = () => Date.now();
const MIN = 60_000;

// ----------------------------------------------------------------- devices

/**
 * dev id -> { key: Buffer, next: Buffer | null, pending: bool, createdAt, name }
 * `next`: the rotated key sent as `welcome.rekey`; `key` stays valid until the
 * phone answers `rekeyed` (or authenticates with `next`).
 */
const devices = new Map();

function newPairing() {
  const dev = crypto.randomBytes(8).toString("hex");
  const key = crypto.randomBytes(32);
  devices.set(dev, { key, next: null, pending: true, createdAt: now(), name: null });
  const payload = { v: 1, name: NAME, hosts: lanHosts(), port: PORT, dev, key: key.toString("base64url") };
  return Buffer.from(JSON.stringify(payload)).toString("base64url");
}

function lanHosts() {
  const all = [];
  for (const list of Object.values(os.networkInterfaces())) {
    for (const a of list ?? []) if (a.family === "IPv4" && !a.internal) all.push(a.address);
  }
  const rank = (ip) => {
    const [a, b] = ip.split(".").map(Number);
    if (a === 192 && b === 168) return 0;
    if (a === 10) return 0;
    if (a === 172 && b >= 16 && b < 32) return 0;
    if (a === 100 && b >= 64 && b < 128) return 1;
    return 2;
  };
  const hosts = all.sort((x, y) => rank(x) - rank(y));
  return hosts.length ? hosts : ["127.0.0.1"];
}

// -------------------------------------------------------------- fake state

const t0 = now();
const projects = [
  { id: "p-kilat", name: "kilat-code", path: "G:/Project/code-editor" },
  { id: "p-shop", name: "landing-page", path: "/home/me/work/landing-page" },
];

const accounts = [
  {
    id: "claude-default", provider: "claude", kind: "claude", label: "Claude Personal", email: "me@example.com", plan: "max", ready: true,
    limitedUntil: null, usage: { updatedAt: t0, windows: [{ label: "5 jam", usedPercent: 42, resetsAt: t0 + 140 * MIN }, { label: "7 hari", usedPercent: 18, resetsAt: t0 + 4 * 1440 * MIN }] },
  },
  {
    id: "claude-work", provider: "claude", kind: "claude", label: "Claude Work", email: "work@example.com", plan: "pro", ready: true,
    limitedUntil: t0 + 95 * MIN, usage: { updatedAt: t0, windows: [{ label: "5 jam", usedPercent: 100, resetsAt: t0 + 95 * MIN }] },
  },
  {
    id: "claude-team", provider: "claude", kind: "claude", label: "Claude Team", email: "team@example.com", plan: "team", ready: true,
    limitedUntil: null, usage: { updatedAt: t0, windows: [{ label: "5 jam", usedPercent: 7, resetsAt: t0 + 200 * MIN }] },
  },
  { id: "codex-default", provider: "codex", kind: "codex", label: "GPT Personal", email: "me@example.com", plan: "plus", ready: true, limitedUntil: null, usage: null },
  { id: "codex-office", provider: "codex", kind: "codex", label: "GPT Office", email: null, plan: null, ready: false, limitedUntil: null, usage: null },
];

const claudeModels = ["opus", "sonnet", "haiku"];
const codexModels = [
  { id: "gpt-5.5-codex", name: "GPT-5.5 Codex" },
  { id: "gpt-5.5", name: "GPT-5.5" },
];

function meta(id, projectId, title, provider, accountId, status, extra = {}) {
  return {
    id, projectId, title, provider, accountId, model: "", mode: "full",
    cwd: projects.find((p) => p.id === projectId).path, worktreeBranch: null, status,
    pinned: false, archived: false, limit: null, waitUntil: null,
    createdAt: t0 - 3 * 86_400_000, updatedAt: t0, ...extra,
  };
}

const limitMsgClaude = "Claude usage limit reached. Your limit will reset at 3pm (Asia/Jakarta).";
const threads = [
  meta("t-run", "p-kilat", tr("Refactor the auth flow", "Refactor alur login"), "claude", "claude-default", "running", { updatedAt: t0 - 40_000 }),
  meta("t-att", "p-kilat", tr("Add end-to-end tests", "Tambah tes end-to-end"), "codex", "codex-default", "attention", { updatedAt: t0 - 4 * MIN }),
  meta("t-lim", "p-kilat", tr("Migrate the database", "Migrasi database"), "claude", "claude-work", "limited", {
    updatedAt: t0 - 12 * MIN,
    limit: { accountId: "claude-work", provider: "claude", at: t0 - 12 * MIN, resetsAt: t0 + 95 * MIN, message: limitMsgClaude },
  }),
  meta("t-wait", "p-kilat", tr("Fix the CI pipeline", "Perbaiki pipeline CI"), "claude", "claude-work", "limited", {
    updatedAt: t0 - 30 * MIN,
    limit: { accountId: "claude-work", provider: "claude", at: t0 - 30 * MIN, resetsAt: t0 + 95 * MIN, message: limitMsgClaude },
    waitUntil: t0 + 96 * MIN,
  }),
  meta("t-ready", "p-shop", tr("Pricing page", "Halaman harga"), "claude", "claude-team", "ready", { pinned: true, updatedAt: t0 - 2 * 3600_000 }),
  meta("t-off", "p-shop", tr("Tidy up the README", "Rapikan README"), "codex", "codex-default", "off", { updatedAt: t0 - 26 * 3600_000 }),
  meta("t-arch", "p-shop", tr("Old experiment", "Eksperimen lama"), "claude", "claude-default", "off", { archived: true, updatedAt: t0 - 9 * 86_400_000 }),
];

const remoteState = () => ({ projects, threads, accounts, claudeModels, codexModels });
const findThread = (id) => threads.find((x) => x.id === id);

// ------------------------------------------------------ fake agent screens

const C = {
  reset: "\x1b[0m", bold: "\x1b[1m", dim: "\x1b[2m", italic: "\x1b[3m",
  orange: "\x1b[38;5;209m", yellow: "\x1b[38;5;221m", green: "\x1b[32m", red: "\x1b[31m", blue: "\x1b[38;5;111m",
  gray: "\x1b[90m", addBg: "\x1b[48;5;22m", delBg: "\x1b[48;5;52m",
};
const nl = "\r\n";

/** Per thread: what its terminal printed (replayed on attach), its size, its typed line. */
const agents = new Map();

function agent(id) {
  let a = agents.get(id);
  if (!a) {
    // the size this PTY had before a phone attached (narrow, so the replay stays readable)
    a = { live: false, cols: 46, rows: 30, history: "", line: "", busy: false, timer: null, spin: null };
    agents.set(id, a);
  }
  return a;
}

function box(lines, width) {
  const w = Math.max(24, Math.min(width, 64));
  const top = `${C.orange}╭${"─".repeat(w - 2)}╮${C.reset}`;
  const bot = `${C.orange}╰${"─".repeat(w - 2)}╯${C.reset}`;
  const body = lines.map((l) => {
    const plain = l.replace(/\x1b\[[0-9;]*m/g, "");
    const cut = plain.length > w - 4 ? l.slice(0, w - 5) + "…" : l;
    const pad = Math.max(0, w - 4 - Math.min(plain.length, w - 4));
    return `${C.orange}│${C.reset} ${cut}${" ".repeat(pad)} ${C.orange}│${C.reset}`;
  });
  return [top, ...body, bot].join(nl);
}

function banner(th, cols) {
  if (th.provider === "codex") {
    return [
      `${C.bold}>_ OpenAI Codex${C.reset} ${C.dim}(v0.164.0)${C.reset}`,
      `${C.dim}model:${C.reset} gpt-5.5-codex   ${C.dim}/model to change${C.reset}`,
      `${C.dim}directory:${C.reset} ${th.cwd}`,
      "",
    ].join(nl);
  }
  return box([`${C.orange}✻${C.reset} ${C.bold}Welcome to Claude Code!${C.reset}`, "", `${C.dim}/help for help, /status for setup${C.reset}`, "", `${C.dim}cwd: ${th.cwd}${C.reset}`], cols) + nl + nl;
}

function rule(cols) {
  return `${C.gray}${"─".repeat(Math.max(10, cols - 1))}${C.reset}`;
}

function prompt(a) {
  return nl + rule(a.cols) + nl + `${C.bold}>${C.reset} `;
}

const scripts = {
  "t-run": () => [
    `${C.bold}>${C.reset} where are sessions created today?`,
    "",
    `${C.green}●${C.reset} ${C.bold}Search${C.reset}(pattern: "createSession")`,
    `  ⎿  Found 4 files`,
    "",
    ...Array.from({ length: 14 }, (_, i) => `     src/${["auth", "api", "jobs", "web"][i % 4]}/session-${i + 1}.ts:${10 + i * 7}`),
    "",
    `${C.green}●${C.reset} Sessions are created in four places. The`,
    `  cookie path and the API token path each keep`,
    `  their own store, which is why logout misses`,
    `  API sessions.`,
    "",
    `${C.bold}>${C.reset} refactor the auth flow to use the new session store`,
    "",
    `${C.green}●${C.reset} I'll start by reading the current auth module.`,
    "",
    `${C.green}●${C.reset} ${C.bold}Read${C.reset}(src/auth/session.ts)`,
    `  ⎿  Read 182 lines`,
    "",
    `${C.green}●${C.reset} ${C.bold}Update${C.reset}(src/auth/session.ts)`,
    `  ⎿  Updated with 24 additions and 9 removals`,
    `     41   export async function current(req) {`,
    `     42 ${C.delBg}-  const token = req.cookies.token${C.reset}`,
    `     42 ${C.addBg}+  const s = await sessions.get(req)${C.reset}`,
    `     43 ${C.addBg}+  if (!s) return null${C.reset}`,
    "",
  ],
  "t-att": () => [
    `${C.bold}›${C.reset} add end-to-end tests for checkout`,
    "",
    `${C.blue}•${C.reset} Added tests/e2e/checkout.spec.ts (3 tests)`,
    "",
    box([`${C.bold}Allow command?${C.reset}`, "", `  pnpm test --filter e2e`, "", `${C.yellow}❯ 1. Yes${C.reset}`, `  2. Yes, and don't ask again`, `  3. No, tell Codex what to do`], 46),
    "",
  ],
  "t-lim": () => [
    `${C.bold}>${C.reset} move the orders table to the new schema`,
    "",
    `${C.green}●${C.reset} ${C.bold}Write${C.reset}(migrations/0042_orders.sql)`,
    `  ⎿  Wrote 58 lines`,
    "",
    `  ⎿  ${C.red}${limitMsgClaude}${C.reset}`,
    "",
  ],
  "t-wait": () => [
    `${C.bold}>${C.reset} why does the CI cache miss on every run?`,
    "",
    `${C.green}●${C.reset} The cache key includes the commit hash, so it`,
    `  never matches. Switching it to the lockfile hash.`,
    "",
    `  ⎿  ${C.red}${limitMsgClaude}${C.reset}`,
    "",
  ],
  "t-ready": () => [
    `${C.bold}>${C.reset} make the pricing cards stack on mobile`,
    "",
    `${C.green}●${C.reset} Done. The cards now stack below 640px and the`,
    `  yearly toggle stays sticky at the top.`,
    "",
  ],
  "t-off": () => [`${C.blue}•${C.reset} README shortened from 412 to 160 lines.`, "", `${C.gray}[agent stopped]${C.reset}`, ""],
  "t-arch": () => [`${C.gray}(nothing here)${C.reset}`],
};

function initialScreen(th) {
  const a = agent(th.id);
  const lines = (scripts[th.id] ?? (() => []))();
  a.history = banner(th, a.cols) + lines.join(nl);
  a.live = th.status !== "off";
  if (a.live && th.status !== "attention") a.history += prompt(a);
}

for (const th of threads) initialScreen(th);

/** Output of a thread's agent: kept for replay, sent to attached phones. */
function out(id, data) {
  const a = agent(id);
  a.history += data;
  if (a.history.length > 200_000) a.history = a.history.slice(-150_000);
  for (const s of sessions) if (s.attached === id) s.send({ t: "term", th: id, ev: { type: "data", data } });
}

function resetTerm(id) {
  const a = agent(id);
  a.history = "";
  for (const s of sessions) if (s.attached === id) s.send({ t: "term", th: id, ev: { type: "reset" } });
}

function setThread(id, patch) {
  const th = findThread(id);
  if (!th) return;
  Object.assign(th, patch, { updatedAt: now() });
  broadcast({ t: "thread", thread: th });
}

function alert(threadId, kind, message) {
  broadcast({ t: "alert", threadId, kind, message });
}

/** A fake answer streamed character by character. */
function respond(id, text, done) {
  const a = agent(id);
  a.busy = true;
  setThread(id, { status: "running" });
  const words = [`${C.green}●${C.reset} `, ...text.split(/(?<= )/)];
  let i = 0;
  clearInterval(a.timer);
  a.timer = setInterval(() => {
    if (i < words.length) {
      out(id, words[i++]);
      return;
    }
    clearInterval(a.timer);
    a.busy = false;
    out(id, prompt(a));
    setThread(id, { status: "ready" });
    alert(id, "done", tr("Agent finished", "Agent selesai"));
    done?.();
  }, 90);
}

/** Typed input: echo it like the TUI's prompt; Enter sends it to the "agent". */
function input(id, data) {
  const a = agent(id);
  const th = findThread(id);
  log(`input ${id}: ${JSON.stringify(data)}${a.live ? "" : " (agent not running, dropped)"}`);
  if (!a.live || !th) return;
  // a paste (bracketed): its new lines stay inside the prompt
  data = data.replace(/\x1b\[200~([\s\S]*?)\x1b\[201~/g, (_, p) => p.replace(/\r/g, "\u2028"));
  if (th.status === "attention" && /^[123]$/.test(data)) {
    out(id, nl + `${C.blue}•${C.reset} ${C.bold}Ran${C.reset} pnpm test --filter e2e` + nl + `  └ ${C.green}3 passed${C.reset} (4.1s)` + nl);
    respond(id, tr("All three checkout tests pass. ", "Ketiga tes checkout lulus. "));
    return;
  }
  for (const seq of data.match(/\x1b\[[0-9;]*[A-Za-z~]|\x1bO[A-D]|\x1b\r|\x1b|[\s\S]/g) ?? []) {
    if (seq === "\r") {
      const text = a.line.trim();
      a.line = "";
      if (!text) {
        out(id, prompt(a));
        continue;
      }
      out(id, nl + nl);
      respond(id, tr(`You said: "${text.replace(/\u2028/g, " / ")}". This is the mock server, so nothing really happens. `, `Kamu menulis: "${text.replace(/\u2028/g, " / ")}". Ini server tiruan, jadi tidak ada yang benar-benar terjadi. `));
    } else if (seq === "\x7f" || seq === "\b") {
      if (a.line) {
        a.line = a.line.slice(0, -1);
        out(id, "\b \b");
      }
    } else if (seq === "\x03") {
      clearInterval(a.timer);
      a.line = "";
      out(id, `${C.dim}^C${C.reset}` + nl + `${C.dim}Interrupted by user${C.reset}` + prompt(a));
      setThread(id, { status: "ready" });
    } else if (seq === "\x1b\r" || seq === "\n" || seq === "\u2028") {
      a.line += "\u2028";
      out(id, nl + "  ");
    } else if (seq === "\t" || seq === "\x1b[Z" || seq.startsWith("\x1b")) {
      // keys without a visible effect here
    } else if (seq >= " ") {
      a.line += seq;
      out(id, seq);
    }
  }
}

function startAgent(id, cols, rows) {
  const th = findThread(id);
  const a = agent(id);
  if (cols > 0) a.cols = cols;
  if (rows > 0) a.rows = rows;
  a.live = true;
  resetTerm(id);
  out(id, banner(th, a.cols) + `${C.dim}Resuming the previous session…${C.reset}` + nl + prompt(a));
  setThread(id, { status: "ready" });
}

/**
 * Resize a thread's PTY. `by`: the session that asked (a phone), or null for
 * the desktop view. Everyone else attached gets `size`.
 */
function resizePty(id, cols, rows, by) {
  const a = agent(id);
  const th = findThread(id);
  if (!a.live || !th || !(cols > 0) || !(rows > 0)) return;
  const changed = a.cols !== cols || a.rows !== rows;
  a.cols = cols;
  a.rows = rows;
  if (!changed) return;
  for (const s of sessions) if (s !== by && s.attached === id) s.send({ t: "size", th: id, cols, rows });
  // a real TUI redraws on SIGWINCH: show the width it now has
  if (!a.busy && th.status !== "running") out(id, `\r\x1b[2K${C.dim}[${cols}×${rows}]${C.reset}` + prompt(a) + a.line);
}

// --desktop-size-every N: the "desktop view" takes its size back every N seconds
const DESKTOP_EVERY = Number(opt("desktop-size-every", 0));
if (DESKTOP_EVERY > 0) {
  setInterval(() => {
    for (const s of sessions) if (s.attached) resizePty(s.attached, 132, 38, null);
  }, DESKTOP_EVERY * 1000);
}

function stopAgent(id) {
  const a = agent(id);
  clearInterval(a.timer);
  a.live = false;
  a.busy = false;
  for (const s of sessions) if (s.attached === id) s.send({ t: "term", th: id, ev: { type: "exit", code: 0 } });
  setThread(id, { status: "off" });
}

// the "running" thread finishes now and then, so alerts and the pulse show up
setInterval(() => {
  const th = findThread("t-run");
  const a = agent("t-run");
  if (!th || !a.live || a.busy || th.status !== "running") return;
  respond("t-run", tr("The auth flow now reads sessions from the new store. Tests pass. ", "Alur login sekarang membaca sesi dari store baru. Tes lulus. "), () => {
    setTimeout(() => {
      if (findThread("t-run")?.status === "ready") {
        out("t-run", "refactor the logout path too" + nl + nl);
        setThread("t-run", { status: "running" });
      }
    }, 25_000);
  });
}, 30_000);

// the spinner of the running thread
setInterval(() => {
  for (const th of threads) {
    const a = agent(th.id);
    // (not while the user is typing: the real TUI keeps its input box apart)
    if (th.status !== "running" || a.busy || !a.live || a.line) continue;
    const secs = Math.floor((now() - th.updatedAt) / 1000);
    const frames = ["·", "✢", "✳", "✶", "✻", "✽"];
    out(th.id, `\r\x1b[2K${C.orange}${frames[secs % frames.length]}${C.reset} ${tr("Refactoring…", "Merapikan…")} ${C.dim}(${secs}s · esc to interrupt)${C.reset}`);
  }
}, 1000);

// ------------------------------------------------------- protocol sessions

const sessions = new Set();

function broadcast(msg) {
  for (const s of sessions) if (s.ready) s.send(msg);
}

let stateTimer = null;
function stateChanged() {
  clearTimeout(stateTimer);
  stateTimer = setTimeout(() => broadcast({ t: "state", ...remoteState() }), 300);
}

const hmac = (key, label, ns, nc) => crypto.createHmac("sha256", key).update(Buffer.concat([Buffer.from(label), ns, nc])).digest();

function nonce(n) {
  const b = Buffer.alloc(12);
  b.writeBigUInt64BE(BigInt(n), 4);
  return b;
}

function seal(key, n, text) {
  const c = crypto.createCipheriv("chacha20-poly1305", key, nonce(n), { authTagLength: 16 });
  const ct = Buffer.concat([c.update(text, "utf8"), c.final()]);
  return Buffer.concat([ct, c.getAuthTag()]).toString("base64");
}

function open(key, n, b64) {
  const raw = Buffer.from(b64, "base64");
  if (raw.length < 16) throw new Error("short");
  const d = crypto.createDecipheriv("chacha20-poly1305", key, nonce(n), { authTagLength: 16 });
  d.setAuthTag(raw.subarray(raw.length - 16));
  return Buffer.concat([d.update(raw.subarray(0, raw.length - 16)), d.final()]).toString("utf8");
}

class Session {
  constructor(ws, ip) {
    this.ws = ws;
    this.ip = ip;
    this.ns = crypto.randomBytes(32);
    this.stage = "hello";
    this.ready = false;
    this.attached = null;
    this.tx = 0;
    this.rx = 0;
    this.idle = null;
    this.deadline = setTimeout(() => this.stage !== "open" && ws.close(), 10_000);
    ws.sendText(JSON.stringify({ t: "hello", proto: 1, ns: this.ns.toString("base64") }));
    this.touch();
  }

  touch() {
    clearTimeout(this.idle);
    this.idle = setTimeout(() => this.ws.close(), 75_000);
  }

  send(msg) {
    if (this.stage !== "open") return;
    this.ws.sendText(seal(this.ks, this.tx++, JSON.stringify(msg)));
  }

  err(code) {
    this.ws.sendText(JSON.stringify({ t: "err", code }));
    this.ws.close();
  }

  onText(text) {
    this.touch();
    if (this.stage === "hello") return this.auth(text);
    let msg;
    try {
      msg = JSON.parse(open(this.kc, this.rx++, text));
    } catch {
      log(`${this.name}: frame didn't decrypt, closing`);
      return this.ws.close();
    }
    this.handle(msg);
  }

  auth(text) {
    let m;
    try {
      m = JSON.parse(text);
    } catch {
      return this.ws.close();
    }
    if (m.t !== "auth") return this.ws.close();
    const d = devices.get(m.dev);
    if (!d) return this.err("unknown_device");
    if (d.pending && now() - d.createdAt > 10 * MIN) return this.err("expired");
    const nc = Buffer.from(String(m.nc), "base64");
    const mac = Buffer.from(String(m.mac), "base64");
    if (nc.length !== 32 || mac.length !== 32) return this.err("bad_auth");
    const matches = (k) => k && crypto.timingSafeEqual(mac, hmac(k, "kilat/1 auth c", this.ns, nc));
    let key;
    if (matches(d.next)) {
      // the phone already uses the rotated key: the old one is gone
      d.key = d.next;
      d.next = null;
      key = d.key;
    } else if (matches(d.key)) key = d.key;
    else return this.err("bad_auth");
    if ([...sessions].filter((s) => s.stage === "open").length >= 8) return this.err("busy");
    this.ws.sendText(JSON.stringify({ t: "ok", mac: hmac(key, "kilat/1 auth s", this.ns, nc).toString("base64") }));
    this.kc = hmac(key, "kilat/1 c2s", this.ns, nc);
    this.ks = hmac(key, "kilat/1 s2c", this.ns, nc);
    this.stage = "open";
    this.dev = m.dev;
    this.name = `${m.name} (${m.client})`;
    clearTimeout(this.deadline);
    if (d.pending) {
      // first use of the QR code: rotate the key, so a photo of it is useless
      d.next = crypto.randomBytes(32);
      d.pending = false;
    }
    // repeated on every welcome until the phone says `rekeyed`
    const rekey = d.next ? d.next.toString("base64") : null;
    d.name = m.name;
    this.send({ t: "welcome", name: NAME, version: VERSION, os: OS, rekey });
    this.ready = true;
    this.send({ t: "state", ...remoteState() });
    log(`${this.name} connected from ${this.ip}${rekey ? " (key rotation sent)" : ""}`);
  }

  res(id, data) {
    this.send({ t: "res", id, ok: true, data: data ?? null });
  }

  fail(id, error) {
    this.send({ t: "res", id, ok: false, error });
  }

  handle(m) {
    const th = m.th ? findThread(m.th) : null;
    const needThread = ["attach", "input", "resize", "start", "stop", "wait", "waitCancel", "continue", "dismissLimit"];
    if (needThread.includes(m.t) && !th) return m.id != null && this.fail(m.id, tr("Thread not found", "Thread tidak ditemukan"));
    switch (m.t) {
      case "ping":
        return this.res(m.id, {});
      case "rekeyed": {
        const d = devices.get(this.dev);
        if (d?.next) {
          d.key = d.next;
          d.next = null;
          log(`${this.name}: new key stored, old key dropped`);
        }
        return;
      }
      case "attach": {
        const a = agent(th.id);
        this.attached = th.id;
        // reset + replay first, then the answer (like the desktop)
        this.send({ t: "term", th: th.id, ev: { type: "reset" } });
        if (a.history) this.send({ t: "term", th: th.id, ev: { type: "data", data: a.history } });
        return this.res(m.id, { live: a.live, cols: a.live ? a.cols : 0, rows: a.live ? a.rows : 0 });
      }
      case "detach":
        this.attached = null;
        return;
      case "input":
        return input(th.id, String(m.data ?? ""));
      case "resize":
        return resizePty(th.id, Number(m.cols), Number(m.rows), this);
      case "start":
        if (agent(th.id).live) return this.fail(m.id, tr("The agent is already running", "Agent sudah berjalan"));
        setTimeout(() => startAgent(th.id, m.cols, m.rows), 600);
        return setTimeout(() => this.res(m.id, {}), 700);
      case "stop":
        stopAgent(th.id);
        return this.res(m.id, {});
      case "switch": {
        const r = m.req ?? {};
        const t2 = findThread(r.threadId);
        const acc = accounts.find((a) => a.id === r.accountId);
        if (!t2 || !acc) return this.fail(m.id, tr("Account not found", "Akun tidak ditemukan"));
        if (!acc.ready) return this.fail(m.id, tr(`Account "${acc.label}" isn't signed in`, `Akun "${acc.label}" belum login`));
        Object.assign(t2, { provider: r.provider, accountId: r.accountId, model: r.model ?? "", mode: r.mode ?? t2.mode, limit: null, waitUntil: null });
        startAgent(t2.id, agent(t2.id).cols, agent(t2.id).rows);
        if (r.reason === "limit") respond(t2.id, tr("Continuing the work that stopped at the limit. ", "Melanjutkan pekerjaan yang terhenti karena limit. "));
        return this.res(m.id, {});
      }
      case "wait":
        setThread(th.id, { waitUntil: Number(m.until) });
        return this.res(m.id, {});
      case "waitCancel":
        setThread(th.id, { waitUntil: null });
        return this.res(m.id, {});
      case "continue":
        setThread(th.id, { limit: null, waitUntil: null });
        respond(th.id, tr("Continuing the work that stopped at the limit. ", "Melanjutkan pekerjaan yang terhenti karena limit. "));
        return this.res(m.id, {});
      case "dismissLimit":
        setThread(th.id, { limit: null, waitUntil: null, status: agent(th.id).live ? "ready" : "off" });
        return this.res(m.id, {});
      case "newThread": {
        if (!projects.some((p) => p.id === m.projectId)) return this.fail(m.id, tr("Project not found", "Project tidak ditemukan"));
        const id = `t-${crypto.randomBytes(3).toString("hex")}`;
        const t3 = meta(id, m.projectId, tr("New thread", "Thread baru"), m.provider || "claude", m.accountId || "claude-default", "off", {
          model: m.model ?? "", mode: m.mode || "full", createdAt: now(), updatedAt: now(),
        });
        threads.unshift(t3);
        agent(id).live = false;
        stateChanged();
        return this.res(m.id, t3);
      }
      default:
        return; // unknown types are ignored
    }
  }

  closed() {
    clearTimeout(this.idle);
    clearTimeout(this.deadline);
    sessions.delete(this);
    if (this.name) log(`${this.name} disconnected`);
  }
}

// --------------------------------------------- minimal WebSocket (RFC 6455)

class Ws {
  constructor(socket) {
    this.socket = socket;
    this.buf = Buffer.alloc(0);
    this.frag = [];
    this.closedFlag = false;
    this.onText = () => {};
    this.onClose = () => {};
    socket.setNoDelay(true);
    socket.on("data", (d) => this.data(d));
    socket.on("close", () => this.end());
    socket.on("error", () => this.end());
  }

  end() {
    if (this.closedFlag) return;
    this.closedFlag = true;
    this.onClose();
  }

  data(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    for (;;) {
      if (this.buf.length < 2) return;
      const b0 = this.buf[0];
      const b1 = this.buf[1];
      const fin = (b0 & 0x80) !== 0;
      const op = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      let len = b1 & 0x7f;
      let off = 2;
      if (len === 126) {
        if (this.buf.length < 4) return;
        len = this.buf.readUInt16BE(2);
        off = 4;
      } else if (len === 127) {
        if (this.buf.length < 10) return;
        len = Number(this.buf.readBigUInt64BE(2));
        off = 10;
      }
      if (len > 1 << 20) return this.close(1009); // > 1 MiB
      if (!masked) return this.close(1002);
      if (this.buf.length < off + 4 + len) return;
      const mask = this.buf.subarray(off, off + 4);
      const payload = Buffer.from(this.buf.subarray(off + 4, off + 4 + len));
      for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      this.buf = this.buf.subarray(off + 4 + len);
      if (op === 0x8) return this.close(1000);
      if (op === 0x9) {
        this.frame(0xa, payload);
        continue;
      }
      if (op === 0xa) continue;
      if (op === 0x1 || op === 0x0) {
        this.frag.push(payload);
        if (fin) {
          const text = Buffer.concat(this.frag).toString("utf8");
          this.frag = [];
          this.onText(text);
        }
      }
    }
  }

  frame(op, payload) {
    if (this.closedFlag || this.socket.destroyed) return;
    const len = payload.length;
    const head = len < 126 ? Buffer.alloc(2) : len < 65536 ? Buffer.alloc(4) : Buffer.alloc(10);
    head[0] = 0x80 | op;
    if (len < 126) head[1] = len;
    else if (len < 65536) {
      head[1] = 126;
      head.writeUInt16BE(len, 2);
    } else {
      head[1] = 127;
      head.writeBigUInt64BE(BigInt(len), 2);
    }
    this.socket.write(Buffer.concat([head, payload]));
  }

  sendText(text) {
    this.frame(0x1, Buffer.from(text, "utf8"));
  }

  close(code = 1000) {
    if (this.closedFlag) return;
    const p = Buffer.alloc(2);
    p.writeUInt16BE(code);
    this.frame(0x8, p);
    this.socket.end();
    this.end();
  }

  kill() {
    this.socket.destroy();
    this.end();
  }
}

// -------------------------------------------------------------- http server

const TYPES = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
  ".woff2": "font/woff2", ".png": "image/png", ".svg": "image/svg+xml", ".webmanifest": "application/manifest+json", ".json": "application/json",
};

const server = http.createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Referrer-Policy", "no-referrer");
  const json = (v) => {
    res.setHeader("Content-Type", "application/json");
    res.end(JSON.stringify(v, null, 2));
  };
  if (url.pathname === "/kilat.json") {
    res.setHeader("Access-Control-Allow-Origin", "*");
    return json({ app: "kilat-code", proto: 1 });
  }
  if (url.pathname.startsWith("/debug/")) return debug(url, json);
  let rel = decodeURIComponent(url.pathname).replace(/^\/+/, "") || "index.html";
  let file = path.join(ROOT, rel);
  if (!file.startsWith(ROOT) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) file = path.join(ROOT, "index.html");
  if (!fs.existsSync(file)) {
    res.statusCode = 503;
    return res.end("dist/remote is missing: run `pnpm build:remote` first\n");
  }
  if (file.endsWith("index.html")) res.setHeader("Cache-Control", "no-store");
  res.setHeader("Content-Type", TYPES[path.extname(file)] ?? "application/octet-stream");
  fs.createReadStream(file).pipe(res);
});

server.on("upgrade", (req, socket) => {
  const url = new URL(req.url, "http://x");
  const key = req.headers["sec-websocket-key"];
  if (url.pathname !== "/ws" || !key) return socket.destroy();
  const accept = crypto.createHash("sha1").update(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  const ws = new Ws(socket);
  const s = new Session(ws, req.socket.remoteAddress);
  sessions.add(s);
  ws.onText = (text) => s.onText(text);
  ws.onClose = () => s.closed();
});

function debug(url, json) {
  const q = url.searchParams;
  switch (url.pathname) {
    case "/debug/pair": {
      const p = newPairing();
      return json({ url: `http://${lanHosts()[0]}:${PORT}/#pair=${p}`, local: `http://localhost:${PORT}/#pair=${p}`, dev: `http://localhost:1421/#pair=${p}` });
    }
    case "/debug/drop":
      for (const s of [...sessions]) s.ws.kill();
      return json({ dropped: true });
    case "/debug/bye": {
      const reason = q.get("reason") === "revoked" ? "revoked" : "disabled";
      for (const s of [...sessions]) {
        if (reason === "revoked" && s.dev) devices.delete(s.dev);
        s.send({ t: "bye", reason });
        s.ws.close();
      }
      return json({ bye: reason });
    }
    case "/debug/limit": {
      const id = q.get("th") ?? "t-ready";
      const th = findThread(id);
      if (!th) return json({ error: "no such thread" });
      setThread(id, { status: "limited", limit: { accountId: th.accountId, provider: th.provider, at: now(), resetsAt: now() + 45 * MIN, message: limitMsgClaude } });
      out(id, nl + `  ⎿  ${C.red}${limitMsgClaude}${C.reset}` + nl);
      alert(id, "limited", limitMsgClaude);
      return json({ limited: id });
    }
    case "/debug/size": {
      // the desktop view takes its size back (default 132×38)
      const id = q.get("th") ?? [...sessions].find((s) => s.attached)?.attached;
      if (!id) return json({ error: "no attached thread" });
      resizePty(id, Number(q.get("cols") ?? 132), Number(q.get("rows") ?? 38), null);
      return json({ resized: id, cols: agent(id).cols, rows: agent(id).rows });
    }
    case "/debug/alert":
      alert(q.get("th") ?? "t-ready", q.get("kind") ?? "done", q.get("message") ?? "");
      return json({ ok: true });
    case "/debug/state":
      return json({ devices: [...devices.keys()], sessions: [...sessions].map((s) => ({ name: s.name, attached: s.attached })), threads });
    default:
      return json({ error: "unknown" });
  }
}

function log(s) {
  console.log(`${new Date().toLocaleTimeString()}  ${s}`);
}

server.listen(PORT, "0.0.0.0", () => {
  const p = newPairing();
  const host = lanHosts()[0];
  console.log(`Kilat Remote mock "${NAME}" on port ${PORT} (serving ${ROOT})`);
  console.log(`  phone / LAN:  http://${host}:${PORT}/#pair=${p}`);
  console.log(`  this PC:      http://localhost:${PORT}/#pair=${p}`);
  console.log(`  dev server:   http://localhost:1421/#pair=${p}   (pnpm dev:remote)`);
  console.log(`  a new link:   http://localhost:${PORT}/debug/pair   (each link pairs one device, valid 10 min)`);
});
