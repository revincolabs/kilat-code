// App state: the paired computers, one live session (connection + the
// computer's state) per computer, the screen stack (kept in history state so
// the Android back button and browser back work), toasts and alerts.
import { Connection, type ConnInfo, type Target } from "./connection";
import { unb64 } from "./crypto";
import { addComputer, loadComputers, parsePairLink, removeComputer, saveKey, updateComputer, type Computer } from "./pairing";
import { isTauri } from "./transport";
import { clientKind, deviceName } from "./device";
import { t } from "./i18n/index.svelte";
import type { AlertKind, ClientNote, ClientReq, RemoteState, TermEvent, ThreadMeta, Welcome } from "./types";

export type View =
  | { screen: "pair" }
  | { screen: "computers" }
  | { screen: "threads"; dev: string }
  | { screen: "thread"; dev: string; th: string };

export type SheetKind = "new" | "limit" | "menu" | "switch";

export interface Session {
  conn: ConnInfo;
  welcome: Omit<Welcome, "rekey"> | null;
  state: RemoteState | null;
}

export interface Toast {
  id: number;
  text: string;
  sub?: string;
  tone: "info" | "ok" | "warn" | "err";
  action?: { label: string; run: () => void };
}

interface NavState {
  kr: View;
  depth: number;
  sheet?: SheetKind;
}

const FONT_KEY = "kilat-remote.font";

function savedFont(): number {
  try {
    const n = Number(localStorage.getItem(FONT_KEY));
    return n >= 9 && n <= 18 ? n : 12;
  } catch {
    return 12;
  }
}

export const app = $state({
  computers: [] as Computer[],
  sessions: {} as Record<string, Session>,
  view: { screen: "pair" } as View,
  sheet: null as SheetKind | null,
  toasts: [] as Toast[],
  fontSize: 12,
  /** ticks for relative times and countdowns */
  now: Date.now(),
});

const conns = new Map<string, Connection>();

// --------------------------------------------------------------- computers

export function computer(dev: string): Computer | undefined {
  return app.computers.find((c) => c.dev === dev);
}

export function session(dev: string | undefined): Session | undefined {
  return dev ? app.sessions[dev] : undefined;
}

function targets(dev: string): Target[] {
  const c = computer(dev);
  if (!c) return [];
  if (!isTauri) {
    // The page comes from a computer: talk to it through the page's own address
    // (through the dev server's proxy too). Another computer is reached directly.
    const here = location.hostname;
    if (c.hosts.includes(here) || app.computers.length === 1) {
      const scheme = location.protocol === "https:" ? "wss" : "ws";
      return [{ host: here, url: `${scheme}://${location.host}/ws` }];
    }
  }
  const hosts = [c.lastHost, ...c.hosts.filter((h) => h !== c.lastHost)].filter((h): h is string => !!h);
  return hosts.map((h) => ({ host: h, url: `ws://${h}:${c.port}/ws` }));
}

function startSession(dev: string) {
  if (conns.has(dev)) return;
  app.sessions[dev] = {
    conn: { status: "idle", code: null, wasOnline: false, retryAt: null, host: null },
    welcome: null,
    state: null,
  };
  const conn = new Connection({
    dev,
    key: () => unb64(computer(dev)?.key ?? ""),
    targets: () => targets(dev),
    deviceName,
    client: clientKind,
    onInfo: (info) => {
      const s = app.sessions[dev];
      if (s) s.conn = info;
      if (info.status === "failed" && info.code === "revoked") revoked(dev);
    },
    onMessage: (m) => onMessage(dev, m),
    // saved before anything else; only a durable save lets the computer drop the old key
    onRekey: (key) => {
      const ok = saveKey(dev, key);
      if (ok) app.computers = loadComputers();
      return ok;
    },
    onHost: (host) => {
      if (computer(dev)?.lastHost !== host) app.computers = updateComputer(dev, { lastHost: host });
    },
  });
  conns.set(dev, conn);
  conn.start();
}

function stopSession(dev: string) {
  conns.get(dev)?.stop();
  conns.delete(dev);
  delete app.sessions[dev];
}

/** Pair with a link (scanned, pasted or from the page address). Returns the device id or null. */
export function pairWith(link: string): string | null {
  const p = parsePairLink(link);
  if (!p) return null;
  // a newer link for the same device or computer replaces the old pairing
  for (const c of app.computers) {
    if (c.dev === p.dev || (c.name === p.name && c.port === p.port && c.hosts.some((h) => p.hosts.includes(h)))) stopSession(c.dev);
  }
  app.computers = addComputer(p);
  startSession(p.dev);
  toast({ text: t().pair.paired(p.name), tone: "ok" });
  return p.dev;
}

export function forget(dev: string) {
  stopSession(dev);
  app.computers = removeComputer(dev);
  leaveComputer(dev);
}

function revoked(dev: string) {
  const name = computer(dev)?.name ?? "";
  forget(dev);
  toast({ text: t().conn.reasons.revoked, sub: name, tone: "warn" });
}

/** Try every computer now (page visible again, network back). */
export function nudgeAll() {
  for (const c of conns.values()) c.nudge();
}

export function retryNow(dev: string) {
  conns.get(dev)?.nudge();
}

export function request<T = unknown>(dev: string, msg: ClientReq, timeoutMs?: number): Promise<T> {
  const c = conns.get(dev);
  if (!c) return Promise.reject(new Error("offline"));
  return c.request<T>(msg, timeoutMs);
}

export function note(dev: string, msg: ClientNote): boolean {
  return conns.get(dev)?.note(msg) ?? false;
}

/** The desktop's error message, or ours for transport errors. */
export function errText(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  if (m === "offline" || m === "disconnected") return t().common.offline;
  if (m === "timeout") return t().common.timeout;
  return m;
}

export function fail(e: unknown) {
  toast({ text: errText(e), tone: "err" });
}

// ---------------------------------------------------------------- messages

/** terminal output, or `size`: the PTY was resized by someone else */
export type TermFeed = TermEvent | { type: "size"; cols: number; rows: number };
type TermListener = (ev: TermFeed) => void;
const termListeners = new Map<string, TermListener>();

/** The open thread view receives its terminal output (and PTY size changes) here. */
export function onTerm(dev: string, th: string, fn: TermListener): () => void {
  const k = `${dev}/${th}`;
  termListeners.set(k, fn);
  return () => {
    if (termListeners.get(k) === fn) termListeners.delete(k);
  };
}

function onMessage(dev: string, m: import("./types").ServerMsg) {
  const s = app.sessions[dev];
  if (!s) return;
  switch (m.t) {
    case "welcome": {
      s.welcome = { name: m.name, version: m.version, os: m.os };
      if (m.name && computer(dev)?.name !== m.name) app.computers = updateComputer(dev, { name: m.name });
      break;
    }
    case "state": {
      s.state = {
        projects: m.projects ?? [],
        threads: m.threads ?? [],
        accounts: m.accounts ?? [],
        claudeModels: m.claudeModels ?? [],
        codexModels: m.codexModels ?? [],
      };
      break;
    }
    case "thread": {
      if (!s.state) break;
      const i = s.state.threads.findIndex((x) => x.id === m.thread.id);
      if (i >= 0) s.state.threads[i] = m.thread;
      else s.state.threads.unshift(m.thread);
      break;
    }
    case "alert":
      alert(dev, m.threadId, m.kind, m.message);
      break;
    case "term":
      termListeners.get(`${dev}/${m.th}`)?.(m.ev);
      break;
    case "size":
      if (m.cols > 0 && m.rows > 0) termListeners.get(`${dev}/${m.th}`)?.({ type: "size", cols: m.cols, rows: m.rows });
      break;
  }
}

export function thread(dev: string, th: string): ThreadMeta | undefined {
  return app.sessions[dev]?.state?.threads.find((x) => x.id === th);
}

function alert(dev: string, th: string, kind: AlertKind, message: string) {
  const v = app.view;
  // the open thread shows it already
  if (v.screen === "thread" && v.dev === dev && v.th === th && !document.hidden) return;
  const meta = thread(dev, th);
  const multi = app.computers.length > 1;
  toast(
    {
      text: `${meta?.title ?? th} · ${t().alerts[kind]}`,
      sub: [multi ? computer(dev)?.name : null, kind === "done" ? null : message].filter(Boolean).join(" · ") || undefined,
      tone: kind === "done" ? "ok" : kind === "error" ? "err" : "warn",
      action: { label: t().alerts.open, run: () => openThread(dev, th) },
    },
    7000,
  );
  try {
    navigator.vibrate?.(kind === "done" ? 50 : [70, 60, 70]);
  } catch {}
}

// ------------------------------------------------------------------ toasts

let toastId = 1;

export function toast(x: Omit<Toast, "id">, ms = 4500) {
  const id = toastId++;
  app.toasts = [...app.toasts.slice(-2), { ...x, id }];
  setTimeout(() => dismissToast(id), ms);
}

export function dismissToast(id: number) {
  app.toasts = app.toasts.filter((x) => x.id !== id);
}

// -------------------------------------------------------------- navigation

function rootView(): View {
  if (!app.computers.length) return { screen: "pair" };
  if (app.computers.length > 1) return { screen: "computers" };
  return { screen: "threads", dev: app.computers[0].dev };
}

function navState(): NavState | null {
  const s = history.state as NavState | null;
  return s && s.kr ? s : null;
}

function apply(s: NavState) {
  app.view = s.kr;
  app.sheet = s.sheet ?? null;
}

/** History entries must be plain data (a $state proxy can't be cloned). */
function put(s: NavState, replace: boolean) {
  const plain = $state.snapshot(s) as NavState;
  if (replace) history.replaceState(plain, "");
  else history.pushState(plain, "");
  apply(plain);
}

/** Go forward to a screen (closing an open sheet in its place). */
export function navigate(view: View) {
  const cur = navState();
  const depth = cur?.depth ?? 0;
  put({ kr: view, depth: cur?.sheet ? depth : depth + 1 }, !!cur?.sheet);
}

/** In-app back: the previous screen, or the root screen. */
export function back() {
  const cur = navState();
  if (cur && cur.depth > 0) history.back();
  else resetTo(rootView());
}

function resetTo(view: View) {
  put({ kr: view, depth: 0 }, true);
}

export function openThread(dev: string, th: string) {
  const v = app.view;
  if (v.screen === "thread" && v.dev === dev && v.th === th) {
    if (app.sheet) closeSheet();
    return;
  }
  navigate({ screen: "thread", dev, th });
}

export function openSheet(kind: SheetKind) {
  const cur = navState() ?? { kr: app.view, depth: 0 };
  if (cur.sheet === kind) return;
  put({ kr: app.view, depth: cur.depth + (cur.sheet ? 0 : 1), sheet: kind }, !!cur.sheet);
}

export function closeSheet() {
  if (navState()?.sheet) history.back();
  else app.sheet = null;
}

/** After pairing from the pair screen: show the new computer's threads. */
export function showPaired(dev: string) {
  const cur = navState();
  if (app.computers.length > 2 && cur && cur.depth > 0 && app.view.screen === "pair") {
    // the computers list is the root already: [computers, …, pair] -> [computers, …, threads]
    put({ kr: { screen: "threads", dev }, depth: cur.depth }, true);
  } else if (app.computers.length > 1) {
    // the second computer: the computers list becomes the root
    resetTo({ screen: "computers" });
    navigate({ screen: "threads", dev });
  } else resetTo({ screen: "threads", dev });
}

function leaveComputer(dev: string) {
  const v = app.view;
  if ((v.screen === "threads" || v.screen === "thread") && v.dev === dev) resetTo(rootView());
  else if (v.screen === "computers" && app.computers.length < 2) resetTo(rootView());
}

export function setFontSize(n: number) {
  app.fontSize = Math.max(9, Math.min(18, n));
  try {
    localStorage.setItem(FONT_KEY, String(app.fontSize));
  } catch {}
}

// -------------------------------------------------------------------- boot

export function boot() {
  app.fontSize = savedFont();
  app.computers = loadComputers();
  // web mode: the QR code opened this page with #pair=…
  let paired: string | null = null;
  if (location.hash.includes("pair=")) {
    const link = location.hash;
    history.replaceState(null, "", location.pathname + location.search);
    paired = pairWith(link);
    if (!paired) toast({ text: t().pair.invalid, tone: "err" }, 6000);
  }
  for (const c of app.computers) startSession(c.dev);

  const saved = navState();
  if (paired) showPaired(paired);
  else if (saved && viewValid(saved.kr)) apply(saved);
  else resetTo(rootView());

  addEventListener("popstate", (e) => {
    const s = e.state as NavState | null;
    if (s?.kr && viewValid(s.kr)) apply(s);
    else resetTo(rootView());
  });
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) {
      app.now = Date.now();
      nudgeAll();
    }
  });
  addEventListener("online", nudgeAll);
  addEventListener("pageshow", (e) => {
    if ((e as PageTransitionEvent).persisted) nudgeAll();
  });
  setInterval(() => (app.now = Date.now()), 15_000);
}

function viewValid(v: View): boolean {
  if (v.screen === "pair") return true;
  if (v.screen === "computers") return app.computers.length > 1;
  return !!computer(v.dev);
}
