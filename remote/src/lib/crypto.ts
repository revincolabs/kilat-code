// PROTOCOL §3–4: the handshake MACs, the session keys and the encrypted frames.
// Pure TypeScript (@noble): WebCrypto is missing on plain-HTTP LAN pages.
// Also runs under `node --experimental-strip-types` for the test vectors.
import { hmac } from "@noble/hashes/hmac.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { chacha20poly1305 } from "@noble/ciphers/chacha.js";

const utf8 = new TextEncoder();
const fromUtf8 = new TextDecoder("utf-8", { fatal: true });

// ------------------------------------------------------------------ base64

/** Standard base64 with padding. Chunked so megabyte frames don't overflow the stack. */
export function b64(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000) as unknown as number[]);
  }
  return btoa(bin);
}

/** Standard or url-safe base64, with or without padding. Throws on garbage. */
export function unb64(s: string): Uint8Array {
  let t = s.trim().replace(/-/g, "+").replace(/_/g, "/");
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(t)) throw new Error("bad base64");
  t = t.replace(/=+$/, "");
  if (t.length % 4 === 1) throw new Error("bad base64");
  t += "===".slice((t.length + 3) % 4);
  const bin = atob(t);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** base64url without padding (the pairing link). */
export function b64url(bytes: Uint8Array): string {
  return b64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function randomBytes(n: number): Uint8Array {
  const out = new Uint8Array(n);
  crypto.getRandomValues(out);
  return out;
}

export function textBytes(s: string): Uint8Array {
  return utf8.encode(s);
}

// --------------------------------------------------------------- handshake

function labelled(key: Uint8Array, label: string, ns: Uint8Array, nc: Uint8Array): Uint8Array {
  const l = utf8.encode(label);
  const msg = new Uint8Array(l.length + ns.length + nc.length);
  msg.set(l, 0);
  msg.set(ns, l.length);
  msg.set(nc, l.length + ns.length);
  return hmac(sha256, key, msg);
}

/** `HMAC(K, "kilat/1 auth c" || ns || nc)` (client) or `… auth s …` (server). */
export function authMac(key: Uint8Array, side: "c" | "s", ns: Uint8Array, nc: Uint8Array): Uint8Array {
  return labelled(key, `kilat/1 auth ${side}`, ns, nc);
}

/** kc: client → server, ks: server → client. */
export function sessionKeys(key: Uint8Array, ns: Uint8Array, nc: Uint8Array): { kc: Uint8Array; ks: Uint8Array } {
  return { kc: labelled(key, "kilat/1 c2s", ns, nc), ks: labelled(key, "kilat/1 s2c", ns, nc) };
}

/** Constant-time comparison. */
export function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i];
  return d === 0;
}

// ------------------------------------------------------------------ frames

/** 4 zero bytes + the frame counter as u64 big-endian. */
export function frameNonce(counter: number): Uint8Array {
  const n = new Uint8Array(12);
  const v = new DataView(n.buffer);
  v.setUint32(4, Math.floor(counter / 0x1_0000_0000));
  v.setUint32(8, counter >>> 0);
  return n;
}

/** One direction of the encrypted channel: its key and its frame counter. */
export class FrameCipher {
  private counter = 0;
  private readonly key: Uint8Array;
  constructor(key: Uint8Array) {
    this.key = key;
  }

  /** JSON text → base64(ciphertext ‖ tag) */
  seal(plaintext: string): string {
    const box = chacha20poly1305(this.key, frameNonce(this.counter++));
    return b64(box.encrypt(utf8.encode(plaintext)));
  }

  /** base64(ciphertext ‖ tag) → JSON text. Throws when the frame doesn't decrypt. */
  open(frame: string): string {
    const box = chacha20poly1305(this.key, frameNonce(this.counter));
    const plain = box.decrypt(unb64(frame));
    this.counter++;
    return fromUtf8.decode(plain);
  }
}
