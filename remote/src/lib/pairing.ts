// PROTOCOL §2: the pairing link and the computers this phone is paired with.
import { b64, unb64 } from "./crypto.ts";

/** A paired computer, saved in localStorage (the key never leaves the phone). */
export interface Computer {
  /** device id the computer gave this phone (16 hex chars) */
  dev: string;
  /** device key, standard base64 of 32 bytes (replaced by `rekey`) */
  key: string;
  /** the computer's name */
  name: string;
  /** its IPv4 addresses, LAN first, then Tailscale */
  hosts: string[];
  port: number;
  /** the last host a connection worked through */
  lastHost: string | null;
  addedAt: number;
}

/**
 * Reads a pairing link: the whole URL, the `#pair=…` fragment, or just its
 * value. Returns null when it isn't a valid Kilat pairing link.
 */
export function parsePairLink(text: string): Omit<Computer, "lastHost" | "addedAt"> | null {
  const s = text.trim();
  const m = /(?:^|[#&?])pair=([A-Za-z0-9_\-+/=]+)/.exec(s);
  const raw = m ? m[1] : /^[A-Za-z0-9_-]{40,}$/.test(s) ? s : null;
  if (!raw) return null;
  try {
    const json = JSON.parse(new TextDecoder().decode(unb64(raw)));
    if (json?.v !== 1) return null;
    const dev = String(json.dev ?? "");
    const key = unb64(String(json.key ?? ""));
    const hosts = Array.isArray(json.hosts) ? json.hosts.map(String).filter((h: string) => /^[\w.:-]+$/.test(h)) : [];
    const port = Number(json.port);
    if (!/^[0-9a-f]{16}$/i.test(dev) || key.length !== 32 || !hosts.length) return null;
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return { dev: dev.toLowerCase(), key: b64(key), name: String(json.name ?? "").slice(0, 80) || hosts[0], hosts, port };
  } catch {
    return null;
  }
}

// ----------------------------------------------------------------- storage

const KEY = "kilat-remote.computers";

function read(): Computer[] {
  try {
    const list = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(list) ? list.filter((c) => c && typeof c.dev === "string" && typeof c.key === "string") : [];
  } catch {
    return [];
  }
}

function write(list: Computer[]): boolean {
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
    return true;
  } catch {
    // storage full or blocked: the session still works, it just isn't remembered
    return false;
  }
}

/**
 * Stores the key from `welcome.rekey` (standard base64 with padding; the
 * pairing link's is base64url, both are accepted) and reads it back.
 * True only when it is durably saved: only then may the phone send `rekeyed`.
 */
export function saveKey(dev: string, key: string): boolean {
  let bytes: Uint8Array;
  try {
    bytes = unb64(key);
  } catch {
    return false;
  }
  if (bytes.length !== 32) return false;
  const norm = b64(bytes);
  const list = read();
  if (!list.some((c) => c.dev === dev)) return false;
  if (!write(list.map((c) => (c.dev === dev ? { ...c, key: norm } : c)))) return false;
  return read().find((c) => c.dev === dev)?.key === norm;
}

export function loadComputers(): Computer[] {
  return read();
}

/**
 * Saves a newly paired computer. A link for the same device replaces it; so
 * does a new link from the same computer (same name and port, a shared
 * address): pairing again means the old pairing is no longer wanted.
 */
export function addComputer(p: Omit<Computer, "lastHost" | "addedAt">): Computer[] {
  const same = (c: Computer) =>
    c.dev === p.dev || (c.name === p.name && c.port === p.port && c.hosts.some((h) => p.hosts.includes(h)));
  const list = [{ ...p, lastHost: null, addedAt: Date.now() }, ...read().filter((c) => !same(c))];
  write(list);
  return list;
}

/** Updates one computer (e.g. its rotated key) right away. */
export function updateComputer(dev: string, patch: Partial<Computer>): Computer[] {
  const list = read().map((c) => (c.dev === dev ? { ...c, ...patch } : c));
  write(list);
  return list;
}

export function removeComputer(dev: string): Computer[] {
  const list = read().filter((c) => c.dev !== dev);
  write(list);
  return list;
}
