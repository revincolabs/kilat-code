//! Kilat Remote crypto (remote/PROTOCOL.md §2–§4): the handshake macs, the
//! session keys, the encrypted frames and the pairing URL.
//!
//! * mac = HMAC-SHA256(K, label || ns || nc)
//! * frames = base64(ChaCha20-Poly1305(key, 4 zero bytes + u64 BE counter, json))

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

pub type Key = [u8; 32];
type HmacSha256 = Hmac<Sha256>;

pub const AUTH_C: &str = "kilat/1 auth c";
pub const AUTH_S: &str = "kilat/1 auth s";
pub const C2S: &str = "kilat/1 c2s";
pub const S2C: &str = "kilat/1 s2c";

fn hmac_of(key: &Key, label: &str, ns: &[u8; 32], nc: &[u8; 32]) -> HmacSha256 {
    // HMAC takes keys of any length.
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("hmac key");
    m.update(label.as_bytes());
    m.update(ns);
    m.update(nc);
    m
}

pub fn mac(key: &Key, label: &str, ns: &[u8; 32], nc: &[u8; 32]) -> [u8; 32] {
    hmac_of(key, label, ns, nc).finalize().into_bytes().into()
}

/// Constant-time check of a mac the other side sent.
pub fn verify(key: &Key, label: &str, ns: &[u8; 32], nc: &[u8; 32], got: &[u8]) -> bool {
    hmac_of(key, label, ns, nc).verify_slice(got).is_ok()
}

pub struct SessionKeys {
    /// client -> server (`kc`)
    pub c2s: Key,
    /// server -> client (`ks`)
    pub s2c: Key,
}

pub fn session_keys(key: &Key, ns: &[u8; 32], nc: &[u8; 32]) -> SessionKeys {
    SessionKeys { c2s: mac(key, C2S, ns, nc), s2c: mac(key, S2C, ns, nc) }
}

/// One direction of the encrypted stream: its key and frame counter.
pub struct Cipher {
    aead: ChaCha20Poly1305,
    counter: u64,
}

impl Cipher {
    pub fn new(key: &Key) -> Self {
        Self { aead: ChaCha20Poly1305::new(key.into()), counter: 0 }
    }

    fn nonce(&self) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&self.counter.to_be_bytes());
        n
    }

    /// Encrypt the next frame: standard base64 of ciphertext + tag.
    pub fn seal(&mut self, plaintext: &[u8]) -> String {
        let nonce = self.nonce();
        // Only fails for plaintexts far beyond any frame we send.
        let ct = self.aead.encrypt(Nonce::from_slice(&nonce), plaintext).unwrap_or_default();
        self.counter += 1;
        STANDARD.encode(ct)
    }

    /// Decrypt the next frame. None: not ours, tampered, replayed or out of
    /// order (the caller closes the connection).
    pub fn open(&mut self, frame: &str) -> Option<Vec<u8>> {
        let ct = STANDARD.decode(frame.trim()).ok()?;
        let nonce = self.nonce();
        let pt = self.aead.decrypt(Nonce::from_slice(&nonce), ct.as_slice()).ok()?;
        self.counter += 1;
        Some(pt)
    }
}

pub fn b64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    STANDARD.decode(s.trim()).ok()
}

pub fn unb64_32(s: &str) -> Option<[u8; 32]> {
    unb64(s)?.try_into().ok()
}

pub fn random<const N: usize>() -> Option<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).ok()?;
    Some(b)
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the pairing QR code carries (field order is part of the format).
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct PairPayload {
    pub v: u32,
    pub name: String,
    pub hosts: Vec<String>,
    pub port: u16,
    pub dev: String,
    /// base64url without padding
    pub key: String,
}

/// `http://<first host>:<port>/#pair=<base64url-no-padding(JSON)>`
pub fn pair_url(name: &str, hosts: &[String], port: u16, dev: &str, key: &Key) -> String {
    let payload = PairPayload {
        v: 1,
        name: name.into(),
        hosts: hosts.to_vec(),
        port,
        dev: dev.into(),
        key: URL_SAFE_NO_PAD.encode(key),
    };
    let json = serde_json::to_string(&payload).unwrap_or_default();
    let host = hosts.first().map(String::as_str).unwrap_or("127.0.0.1");
    format!("http://{host}:{port}/#pair={}", URL_SAFE_NO_PAD.encode(json))
}

/// Read a pairing URL back (what the phone does with the QR code).
#[allow(dead_code)]
pub fn parse_pair_url(url: &str) -> Option<(PairPayload, Key)> {
    let frag = url.split_once('#')?.1;
    let data = frag.split('&').find_map(|kv| kv.strip_prefix("pair="))?;
    let json = URL_SAFE_NO_PAD.decode(data.trim_end_matches('=')).ok()?;
    let p: PairPayload = serde_json::from_slice(&json).ok()?;
    let key: Key = URL_SAFE_NO_PAD.decode(p.key.trim_end_matches('=')).ok()?.try_into().ok()?;
    Some((p, key))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn seq(start: u8) -> [u8; 32] {
        std::array::from_fn(|i| start + i as u8)
    }

    // remote/PROTOCOL.md §4 test vectors.
    const AUTH_C_MAC: &str = "et5iFEZ+YQ0R/wFXn8mHovmd+Fm5YXWC+dpyWb59Iss=";
    const AUTH_S_MAC: &str = "Va8+Brpc49izqQRfzWnUBaiSzSPgXJEyUEOketgudd0=";
    const KC: &str = "wY4czcAYdvmS617tutOoY5qpSQNQkAOZsVS6ySkEkXY=";
    const KS: &str = "+cHZwLVtlmwAoEgsvP32qzXQnwDz3ZzKC38zmiqqsDA=";
    const C2S_0: &str = "heuC+3c0hg0d5/J9byha/LszijQHBg1LcLUO1wy5gzFpT8c=";
    const C2S_1: &str = "E4c//0T3R0UwuVvqFOISSBQ/Ds7EAOE1tlASYxZKnPcXLWU=";
    const S2C_0: &str = "H5k/KHPi+qW8FtPt/TRLH0h1izYQRS5WBRKJDmv/6bxORyssxwlPJAjs6zkcXS8=";
    const PAIR_URL: &str = "http://192.168.1.5:47420/#pair=eyJ2IjoxLCJuYW1lIjoibGFwdG9wIiwiaG9zdHMiOlsiMTkyLjE2OC4xLjUiLCIxMDAuMTAxLjEwMi4xMDMiXSwicG9ydCI6NDc0MjAsImRldiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJrZXkiOiJBQUVDQXdRRkJnY0lDUW9MREEwT0R4QVJFaE1VRlJZWEdCa2FHeHdkSGg4In0";

    #[test]
    fn inputs_match_the_spec() {
        assert_eq!(b64(&seq(0x00)), "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
        assert_eq!(b64(&seq(0x20)), "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=");
        assert_eq!(b64(&seq(0x40)), "QEFCQ0RFRkdISUpLTE1OT1BRUlNUVVZXWFlaW1xdXl8=");
    }

    #[test]
    fn handshake_vectors() {
        let (k, ns, nc) = (seq(0x00), seq(0x20), seq(0x40));
        assert_eq!(b64(&mac(&k, AUTH_C, &ns, &nc)), AUTH_C_MAC);
        assert_eq!(b64(&mac(&k, AUTH_S, &ns, &nc)), AUTH_S_MAC);
        let keys = session_keys(&k, &ns, &nc);
        assert_eq!(b64(&keys.c2s), KC);
        assert_eq!(b64(&keys.s2c), KS);
        assert!(verify(&k, AUTH_C, &ns, &nc, &unb64(AUTH_C_MAC).unwrap()));
        let mut bad = unb64(AUTH_C_MAC).unwrap();
        bad[31] ^= 1;
        assert!(!verify(&k, AUTH_C, &ns, &nc, &bad));
        assert!(!verify(&k, AUTH_C, &ns, &nc, &bad[..16]));
        assert!(!verify(&k, AUTH_S, &ns, &nc, &unb64(AUTH_C_MAC).unwrap()));
    }

    #[test]
    fn frame_vectors() {
        let keys = session_keys(&seq(0x00), &seq(0x20), &seq(0x40));
        let mut c2s = Cipher::new(&keys.c2s);
        assert_eq!(c2s.seal(br#"{"t":"ping","id":1}"#), C2S_0);
        assert_eq!(c2s.seal(br#"{"t":"ping","id":2}"#), C2S_1);
        let mut s2c = Cipher::new(&keys.s2c);
        assert_eq!(s2c.seal(br#"{"t":"welcome","name":"laptop"}"#), S2C_0);

        // The server side reads them back in order...
        let mut rx = Cipher::new(&keys.c2s);
        assert_eq!(rx.open(C2S_0).unwrap(), br#"{"t":"ping","id":1}"#);
        assert_eq!(rx.open(C2S_1).unwrap(), br#"{"t":"ping","id":2}"#);
        // ...and rejects a replay, a reordering, the wrong key and tampering.
        let mut rx = Cipher::new(&keys.c2s);
        assert!(rx.open(C2S_1).is_none());
        let mut rx = Cipher::new(&keys.s2c);
        assert!(rx.open(C2S_0).is_none());
        let mut raw = unb64(C2S_0).unwrap();
        raw[0] ^= 1;
        assert!(Cipher::new(&keys.c2s).open(&b64(&raw)).is_none());
        assert!(Cipher::new(&keys.c2s).open("not base64!").is_none());
    }

    #[test]
    fn pair_url_vector() {
        let hosts = vec!["192.168.1.5".to_string(), "100.101.102.103".to_string()];
        assert_eq!(pair_url("laptop", &hosts, 47420, "0123456789abcdef", &seq(0)), PAIR_URL);
        let (p, key) = parse_pair_url(PAIR_URL).unwrap();
        assert_eq!(p.v, 1);
        assert_eq!(p.name, "laptop");
        assert_eq!(p.hosts, hosts);
        assert_eq!(p.port, 47420);
        assert_eq!(p.dev, "0123456789abcdef");
        assert_eq!(key, seq(0));
        assert!(parse_pair_url("http://192.168.1.5:47420/").is_none());
    }

    #[test]
    fn helpers() {
        assert_eq!(hex(&[0x01, 0xab, 0xff]), "01abff");
        assert!(unb64_32(&b64(&[1u8; 31])).is_none());
        assert_eq!(unb64_32(&b64(&[7u8; 32])), Some([7u8; 32]));
        let a = random::<32>().unwrap();
        let b = random::<32>().unwrap();
        assert_ne!(a, b);
    }
}
