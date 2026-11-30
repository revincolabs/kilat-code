// PROTOCOL §4 test vectors. Run: pnpm test:remote
import { test } from "node:test";
import assert from "node:assert/strict";
import { authMac, b64, frameNonce, FrameCipher, sameBytes, sessionKeys, unb64 } from "../src/lib/crypto.ts";
import { parsePairLink } from "../src/lib/pairing.ts";

const seq = (start: number) => Uint8Array.from({ length: 32 }, (_, i) => start + i);
const K = seq(0x00);
const ns = seq(0x20);
const nc = seq(0x40);

test("inputs encode like the spec", () => {
  assert.equal(b64(K), "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
  assert.equal(b64(ns), "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=");
  assert.equal(b64(nc), "QEFCQ0RFRkdISUpLTE1OT1BRUlNUVVZXWFlaW1xdXl8=");
});

test("handshake MACs", () => {
  assert.equal(b64(authMac(K, "c", ns, nc)), "et5iFEZ+YQ0R/wFXn8mHovmd+Fm5YXWC+dpyWb59Iss=");
  assert.equal(b64(authMac(K, "s", ns, nc)), "Va8+Brpc49izqQRfzWnUBaiSzSPgXJEyUEOketgudd0=");
});

test("session keys", () => {
  const { kc, ks } = sessionKeys(K, ns, nc);
  assert.equal(b64(kc), "wY4czcAYdvmS617tutOoY5qpSQNQkAOZsVS6ySkEkXY=");
  assert.equal(b64(ks), "+cHZwLVtlmwAoEgsvP32qzXQnwDz3ZzKC38zmiqqsDA=");
});

test("client → server frames #0 and #1", () => {
  const c2s = new FrameCipher(sessionKeys(K, ns, nc).kc);
  assert.equal(c2s.seal('{"t":"ping","id":1}'), "heuC+3c0hg0d5/J9byha/LszijQHBg1LcLUO1wy5gzFpT8c=");
  assert.equal(c2s.seal('{"t":"ping","id":2}'), "E4c//0T3R0UwuVvqFOISSBQ/Ds7EAOE1tlASYxZKnPcXLWU=");
});

test("server → client frame #0 decrypts", () => {
  const s2c = new FrameCipher(sessionKeys(K, ns, nc).ks);
  assert.equal(s2c.open("H5k/KHPi+qW8FtPt/TRLH0h1izYQRS5WBRKJDmv/6bxORyssxwlPJAjs6zkcXS8="), '{"t":"welcome","name":"laptop"}');
});

test("replayed, reordered or tampered frames are rejected", () => {
  const { kc } = sessionKeys(K, ns, nc);
  const frame0 = "heuC+3c0hg0d5/J9byha/LszijQHBg1LcLUO1wy5gzFpT8c=";
  const frame1 = "E4c//0T3R0UwuVvqFOISSBQ/Ds7EAOE1tlASYxZKnPcXLWU=";
  const rx = new FrameCipher(kc);
  assert.throws(() => rx.open(frame1)); // #1 before #0
  assert.equal(rx.open(frame0), '{"t":"ping","id":1}');
  assert.throws(() => rx.open(frame0)); // replay of #0
  const bytes = unb64(frame1);
  bytes[3] ^= 1;
  assert.throws(() => rx.open(b64(bytes))); // tampered
  assert.equal(rx.open(frame1), '{"t":"ping","id":2}');
});

test("nonce is 4 zero bytes + u64 big-endian counter", () => {
  assert.deepEqual([...frameNonce(0)], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual([...frameNonce(0x0102)], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]);
  assert.deepEqual([...frameNonce(2 ** 32 + 5)], [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 5]);
});

test("constant-time compare", () => {
  assert.ok(sameBytes(seq(1), seq(1)));
  assert.ok(!sameBytes(seq(1), seq(2)));
  assert.ok(!sameBytes(seq(1), seq(1).subarray(1)));
});

test("large frames round-trip", () => {
  const big = "x".repeat(1_500_000) + "é✓";
  const a = new FrameCipher(K);
  const b = new FrameCipher(K);
  assert.equal(b.open(a.seal(big)), big);
});

const PAIR_URL =
  "http://192.168.1.5:47420/#pair=eyJ2IjoxLCJuYW1lIjoibGFwdG9wIiwiaG9zdHMiOlsiMTkyLjE2OC4xLjUiLCIxMDAuMTAxLjEwMi4xMDMiXSwicG9ydCI6NDc0MjAsImRldiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJrZXkiOiJBQUVDQXdRRkJnY0lDUW9MREEwT0R4QVJFaE1VRlJZWEdCa2FHeHdkSGg4In0";

test("pairing link from the spec", () => {
  const want = {
    dev: "0123456789abcdef",
    key: "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
    name: "laptop",
    hosts: ["192.168.1.5", "100.101.102.103"],
    port: 47420,
  };
  assert.deepEqual(parsePairLink(PAIR_URL), want);
  assert.deepEqual(parsePairLink("  " + PAIR_URL.split("#")[1] + "\n"), want);
  assert.deepEqual(parsePairLink(PAIR_URL.split("pair=")[1]), want);
});

test("not a pairing link", () => {
  assert.equal(parsePairLink(""), null);
  assert.equal(parsePairLink("http://192.168.1.5:47420/"), null);
  assert.equal(parsePairLink("#pair=%%%"), null);
  assert.equal(parsePairLink("#pair=" + btoa('{"v":2}')), null);
});
