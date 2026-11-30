//! Loopback tests of the server core with an in-memory backend and a
//! tungstenite client speaking the protocol.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::remote::crypto::tests::seq;

const DEV: &str = "0123456789abcdef";
const STEP: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Mock {
    devices: Mutex<Vec<RemoteDeviceRec>>,
    keys: Mutex<HashMap<String, Key>>,
    next: Mutex<HashMap<String, Key>>,
    writes: Mutex<Vec<(String, String)>>,
    sizes: Mutex<HashMap<String, (u16, u16)>>,
    sinks: Mutex<Vec<TermSink>>,
    detached: Mutex<Vec<u64>>,
    changes: AtomicUsize,
}

impl Mock {
    fn add(&self, id: &str, key: Key, paired: bool, created_at: i64) {
        self.devices.lock().push(RemoteDeviceRec { id: id.into(), paired, created_at, ..Default::default() });
        self.keys.lock().insert(id.into(), key);
    }
}

impl Backend for Mock {
    fn computer_name(&self) -> String {
        "laptop".into()
    }
    fn version(&self) -> String {
        "9.9.9".into()
    }
    fn device(&self, id: &str) -> Option<RemoteDeviceRec> {
        self.devices.lock().iter().find(|d| d.id == id).cloned()
    }
    fn device_key(&self, id: &str) -> Option<Key> {
        self.keys.lock().get(id).copied()
    }
    fn device_next_key(&self, id: &str) -> Option<Key> {
        self.next.lock().get(id).copied()
    }
    fn pair_device(&self, id: &str, next: &Key) -> anyhow::Result<()> {
        self.next.lock().insert(id.into(), *next);
        for d in self.devices.lock().iter_mut().filter(|d| d.id == id) {
            d.paired = true;
        }
        Ok(())
    }
    fn promote_key(&self, id: &str) -> anyhow::Result<()> {
        let k = self.next.lock().remove(id).ok_or_else(|| anyhow::anyhow!("no next key"))?;
        self.keys.lock().insert(id.into(), k);
        Ok(())
    }
    fn device_seen(&self, id: &str, hello: Option<(&str, &str)>) {
        for d in self.devices.lock().iter_mut().filter(|d| d.id == id) {
            if let Some((name, client)) = hello {
                if d.name.is_empty() {
                    d.name = name.into();
                }
                d.client = client.into();
            }
            d.last_seen = Some(now_ms());
        }
    }
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }
    fn asset(&self, path: &str) -> Asset {
        match path {
            "index.html" => Asset::Found { bytes: b"<p>remote</p>".to_vec(), mime: mime_for(path).into() },
            _ => Asset::NotFound,
        }
    }
    fn state(&self) -> Value {
        json!({ "projects": [], "threads": [], "accounts": [], "claudeModels": ["opus"], "codexModels": [] })
    }
    fn attach(&self, th: &str, sink: TermSink) -> anyhow::Result<AttachInfo> {
        if th != "t1" {
            anyhow::bail!("Thread not found");
        }
        sink(r#"{"type":"reset"}"#.into());
        sink(r#"{"type":"data","data":"hello"}"#.into());
        let mut sinks = self.sinks.lock();
        sinks.push(sink);
        Ok(AttachInfo { view_id: sinks.len() as u64, live: self.sizes.lock().contains_key(th) })
    }
    fn detach(&self, _th: &str, view_id: u64) {
        self.detached.lock().push(view_id);
    }
    fn size(&self, th: &str) -> Option<(u16, u16)> {
        self.sizes.lock().get(th).copied()
    }
    fn resize(&self, th: &str, cols: u16, rows: u16) -> Option<(u16, u16)> {
        let mut sizes = self.sizes.lock();
        if let Some(s) = sizes.get_mut(th) {
            *s = (cols, rows);
        }
        sizes.get(th).copied()
    }
    fn write(&self, th: &str, data: &str) -> anyhow::Result<()> {
        if th != "t1" {
            anyhow::bail!("The agent isn't running");
        }
        self.writes.lock().push((th.into(), data.into()));
        Ok(())
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

async fn start(mock: Arc<Mock>) -> (Arc<Hub>, SocketAddr) {
    let hub = Hub::new(mock);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.set_nonblocking(true).unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(hub.serve(l));
    (hub, addr)
}

/// A WebSocket client (handshake written by hand, checked against RFC 6455).
async fn ws_connect(addr: SocketAddr) -> Ws {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(
        b"GET /ws HTTP/1.1\r\nHost: kilat\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
          Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
    )
    .await
    .unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).await.unwrap();
        head.push(b[0]);
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"), "{head}");
    WebSocketStream::from_raw_socket(s, Role::Client, None).await
}

async fn recv_plain(ws: &mut Ws) -> Value {
    loop {
        match timeout(STEP, ws.next()).await.expect("in time").expect("open").expect("frame") {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => continue,
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// True once the server closed the connection.
async fn closed(ws: &mut Ws) -> bool {
    loop {
        match timeout(STEP, ws.next()).await {
            Err(_) => return false,
            Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_)))) => return true,
            Ok(Some(Ok(_))) => continue,
        }
    }
}

struct Client {
    ws: Ws,
    tx: Cipher,
    rx: Cipher,
}

impl Client {
    async fn send(&mut self, v: Value) {
        let frame = self.tx.seal(v.to_string().as_bytes());
        self.ws.send(Message::text(frame)).await.unwrap();
    }

    async fn recv(&mut self) -> Value {
        loop {
            match timeout(STEP, self.ws.next()).await.expect("in time").expect("open").expect("frame") {
                Message::Text(t) => {
                    let plain = self.rx.open(t.as_str()).expect("decrypts");
                    return serde_json::from_slice(&plain).unwrap();
                }
                Message::Ping(_) | Message::Pong(_) => continue,
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    /// The next message of type `t` (others skipped).
    async fn recv_t(&mut self, t: &str) -> Value {
        loop {
            let v = self.recv().await;
            if v["t"] == t {
                return v;
            }
        }
    }

    /// Request and wait for its answer.
    async fn call(&mut self, mut v: Value, id: u64) -> Value {
        v["id"] = id.into();
        self.send(v).await;
        loop {
            let r = self.recv_t("res").await;
            if r["id"] == id {
                return r;
            }
        }
    }
}

/// Full handshake. Err: the `err` code the server answered.
async fn connect(addr: SocketAddr, dev: &str, key: &Key) -> Result<(Client, Value), String> {
    let mut ws = ws_connect(addr).await;
    let hello = recv_plain(&mut ws).await;
    if hello["t"] == "err" {
        return Err(hello["code"].as_str().unwrap().into());
    }
    assert_eq!(hello["t"], "hello");
    assert_eq!(hello["proto"], 1);
    let ns = crypto::unb64_32(hello["ns"].as_str().unwrap()).unwrap();
    let nc: [u8; 32] = crypto::random().unwrap();
    let mac = crypto::mac(key, crypto::AUTH_C, &ns, &nc);
    let auth = json!({
        "t": "auth", "dev": dev, "nc": crypto::b64(&nc), "mac": crypto::b64(&mac),
        "name": "Pixel 8", "client": "android",
    });
    ws.send(Message::text(auth.to_string())).await.unwrap();
    let r = recv_plain(&mut ws).await;
    if r["t"] == "err" {
        assert!(closed(&mut ws).await);
        return Err(r["code"].as_str().unwrap().into());
    }
    assert_eq!(r["t"], "ok");
    // The client checks it talks to the computer it paired with.
    let smac = crypto::unb64(r["mac"].as_str().unwrap()).unwrap();
    assert!(crypto::verify(key, crypto::AUTH_S, &ns, &nc, &smac));
    let keys = crypto::session_keys(key, &ns, &nc);
    let mut c = Client { ws, tx: Cipher::new(&keys.c2s), rx: Cipher::new(&keys.s2c) };
    let welcome = c.recv().await;
    assert_eq!(welcome["t"], "welcome");
    Ok((c, welcome))
}

/// Wait (a little) for something the server does in the background.
async fn until(f: impl Fn() -> bool) -> bool {
    for _ in 0..150 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    f()
}

async fn http(addr: SocketAddr, request: &str) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = timeout(STEP, s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn pairs_rekeys_and_talks_encrypted() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), false, now_ms());
        let (hub, addr) = start(mock.clone()).await;

        // First use of the pending device: a new key comes with `welcome`.
        let (mut c, welcome) = connect(addr, DEV, &seq(0)).await.unwrap();
        assert_eq!(welcome["name"], "laptop");
        assert_eq!(welcome["version"], "9.9.9");
        assert_eq!(welcome["os"], std::env::consts::OS);
        let k1 = crypto::unb64_32(welcome["rekey"].as_str().unwrap()).unwrap();
        assert_ne!(k1, seq(0));
        // Stored as the next key until the phone confirms it.
        assert_eq!(mock.device_key(DEV), Some(seq(0)));
        assert_eq!(mock.device_next_key(DEV), Some(k1));
        let rec = mock.device(DEV).unwrap();
        assert!(rec.paired);
        assert_eq!(rec.name, "Pixel 8");
        assert_eq!(rec.client, "android");
        assert!(rec.last_seen.is_some());
        assert!(mock.changes.load(Ordering::SeqCst) >= 1);

        let state = c.recv().await;
        assert_eq!(state["t"], "state");
        assert_eq!(state["claudeModels"], json!(["opus"]));
        assert!(hub.connected().contains(DEV));
        c.send(json!({ "t": "rekeyed" })).await;
        assert!(until(|| mock.device_key(DEV) == Some(k1)).await);
        assert_eq!(mock.device_next_key(DEV), None);

        c.send(json!({ "t": "ping", "id": 1 })).await;
        assert_eq!(c.recv().await, json!({ "t": "res", "id": 1, "ok": true, "data": {} }));

        // Unknown types are ignored, the connection stays.
        c.send(json!({ "t": "fromTheFuture", "id": 2 })).await;
        let r = c.call(json!({ "t": "input", "th": "t1", "data": "hi" }), 3).await;
        assert_eq!(r["ok"], true);
        let r = c.call(json!({ "t": "input", "th": "zz", "data": "x" }), 4).await;
        assert_eq!(r["ok"], false);
        assert_eq!(r["error"], "The agent isn't running");
        assert_eq!(mock.writes.lock().clone(), vec![("t1".to_string(), "hi".to_string())]);
        let r = c.call(json!({ "t": "switch", "req": { "nope": 1 } }), 5).await;
        assert_eq!(r["ok"], false);

        // App events reach the phone.
        hub.on_agent_event(r#"{"type":"alert","threadId":"t1","kind":"done","message":"fin"}"#);
        assert_eq!(c.recv_t("alert").await, json!({ "t": "alert", "threadId": "t1", "kind": "done", "message": "fin" }));
        hub.on_agent_event(r#"{"type":"thread","thread":{"id":"t1","title":"x"}}"#);
        assert_eq!(c.recv_t("thread").await["thread"]["id"], "t1");
        hub.request_state();
        assert_eq!(c.recv_t("state").await["t"], "state");

        // The QR code's key is useless now; the new key works, no second rekey.
        assert_eq!(connect(addr, DEV, &seq(0)).await.err().as_deref(), Some("bad_auth"));
        let (mut c2, w2) = connect(addr, DEV, &k1).await.unwrap();
        assert!(w2["rekey"].is_null());

        // Removing the device closes its connections.
        hub.close_device(DEV, "revoked");
        assert_eq!(c.recv_t("bye").await["reason"], "revoked");
        assert_eq!(c2.recv_t("bye").await["reason"], "revoked");
        assert!(closed(&mut c.ws).await);
        assert!(closed(&mut c2.ws).await);
        for _ in 0..50 {
            if hub.connected().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(hub.connected().is_empty());
        hub.stop("disabled");
    });
}

#[test]
fn refuses_bad_handshakes_then_bans() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        let paired = "aaaaaaaaaaaaaaaa";
        mock.add(paired, seq(0), true, now_ms());
        mock.add("bbbbbbbbbbbbbbbb", seq(1), false, now_ms() - PENDING_TTL_MS - 1000);
        let (hub, addr) = start(mock.clone()).await;

        assert_eq!(connect(addr, "ffffffffffffffff", &seq(0)).await.err().as_deref(), Some("unknown_device"));
        assert_eq!(connect(addr, "bbbbbbbbbbbbbbbb", &seq(1)).await.err().as_deref(), Some("expired"));
        assert!(!mock.device("bbbbbbbbbbbbbbbb").unwrap().paired);
        assert_eq!(connect(addr, paired, &seq(9)).await.err().as_deref(), Some("bad_auth"));
        {
            let mut ws = ws_connect(addr).await;
            assert_eq!(recv_plain(&mut ws).await["t"], "hello");
            ws.send(Message::text("not json")).await.unwrap();
            assert_eq!(recv_plain(&mut ws).await, json!({ "t": "err", "code": "bad_auth" }));
        }
        // Four failures: still served.
        assert!(connect(addr, paired, &seq(0)).await.is_ok());
        assert!(http(addr, "GET /kilat.json HTTP/1.1\r\nHost: k\r\n\r\n").await.starts_with("HTTP/1.1 200"));
        // The fifth bans the IP for a minute.
        assert_eq!(connect(addr, paired, &seq(9)).await.err().as_deref(), Some("bad_auth"));
        assert_eq!(http(addr, "GET /kilat.json HTTP/1.1\r\nHost: k\r\n\r\n").await, "");
        hub.stop("disabled");
    });
}

#[test]
fn serves_web_app_files() {
    runtime().block_on(async {
        let (hub, addr) = start(Arc::new(Mock::default())).await;
        let r = http(addr, "GET /kilat.json HTTP/1.1\r\nHost: k\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(r.contains("Content-Type: application/json\r\n"));
        assert!(r.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(r.contains("Referrer-Policy: no-referrer\r\n"));
        assert!(r.ends_with("\r\n\r\n{\"app\":\"kilat-code\",\"proto\":1}"));

        let r = http(addr, "GET /?x=1 HTTP/1.1\r\nHost: k\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(r.contains("Cache-Control: no-store\r\n"));
        assert!(r.contains("Content-Type: text/html; charset=utf-8\r\n"));
        assert!(r.ends_with("<p>remote</p>"));

        let r = http(addr, "HEAD /index.html HTTP/1.1\r\nHost: k\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 200 OK\r\n") && r.ends_with("\r\n\r\n"));
        assert!(http(addr, "GET /app.js HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 404"));
        assert!(http(addr, "GET /../Cargo.toml HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 404"));
        assert!(http(addr, "GET /%2e%2e/x HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 404"));
        assert!(http(addr, "POST / HTTP/1.1\r\nContent-Length: 0\r\n\r\n").await.starts_with("HTTP/1.1 405"));
        assert!(http(addr, "GET /ws HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 426"));
        assert_eq!(http(addr, "garbage\r\n\r\n").await, "");
        hub.stop("disabled");
    });
}

#[test]
fn busy_limits_and_disable() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), true, now_ms());
        let (hub, addr) = start(mock.clone()).await;

        // 8 open connections at most (handshaking ones count).
        let mut open = Vec::new();
        for _ in 0..MAX_WS {
            let mut ws = ws_connect(addr).await;
            assert_eq!(recv_plain(&mut ws).await["t"], "hello");
            open.push(ws);
        }
        let mut ninth = ws_connect(addr).await;
        assert_eq!(recv_plain(&mut ninth).await, json!({ "t": "err", "code": "busy" }));
        drop(open);
        tokio::time::sleep(Duration::from_millis(300)).await;

        // A client frame over 1 MiB closes the connection.
        let (mut c, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        c.ws.send(Message::text("A".repeat(MAX_CLIENT_FRAME + 16))).await.unwrap();
        assert!(closed(&mut c.ws).await);

        // A frame that doesn't decrypt (here: a replay) closes it too.
        let (mut c, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        let mut replay = Cipher::new(&[0u8; 32]);
        c.ws.send(Message::text(replay.seal(b"{}"))).await.unwrap();
        assert!(closed(&mut c.ws).await);

        // Turning remote control off says why and closes everything.
        let (mut c, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        hub.stop("disabled");
        assert_eq!(c.recv_t("bye").await["reason"], "disabled");
        assert!(closed(&mut c.ws).await);
        assert!(!hub.running());
    });
}

#[test]
fn terminal_streams_and_size_goes_back() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), true, now_ms());
        mock.sizes.lock().insert("t1".into(), (120, 40));
        let (hub, addr) = start(mock.clone()).await;
        let (mut c, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        c.recv_t("state").await;

        let r = c.call(json!({ "t": "attach", "th": "nope" }), 1).await;
        assert_eq!(r["ok"], false);

        c.send(json!({ "t": "attach", "id": 2, "th": "t1" })).await;
        assert_eq!(c.recv().await, json!({ "t": "term", "th": "t1", "ev": { "type": "reset" } }));
        assert_eq!(c.recv().await, json!({ "t": "size", "th": "t1", "cols": 120, "rows": 40 }));
        assert_eq!(c.recv().await, json!({ "t": "term", "th": "t1", "ev": { "type": "data", "data": "hello" } }));
        assert_eq!(c.recv().await, json!({ "t": "res", "id": 2, "ok": true, "data": { "live": true, "cols": 120, "rows": 40 } }));

        // Live output goes through the sink the backend got.
        let sink = mock.sinks.lock()[0].clone();
        assert!(sink(r#"{"type":"exit","code":null}"#.into()));
        assert_eq!(c.recv().await, json!({ "t": "term", "th": "t1", "ev": { "type": "exit", "code": null } }));

        // The phone's size, then the desktop's size back on detach.
        c.send(json!({ "t": "resize", "th": "t1", "cols": 50, "rows": 30 })).await;
        c.send(json!({ "t": "resize", "th": "t1", "cols": 48, "rows": 30 })).await;
        c.call(json!({ "t": "ping" }), 3).await;
        assert_eq!(mock.size("t1"), Some((48, 30)));
        c.call(json!({ "t": "detach" }), 4).await;
        assert_eq!(mock.size("t1"), Some((120, 40)));
        assert_eq!(mock.detached.lock().clone(), vec![1]);
        assert!(!sink(r#"{"type":"reset"}"#.into()), "a detached view stops");

        // The desktop took the terminal back meanwhile: leave its size.
        c.call(json!({ "t": "attach", "th": "t1" }), 5).await;
        c.send(json!({ "t": "resize", "th": "t1", "cols": 50, "rows": 30 })).await;
        c.call(json!({ "t": "ping" }), 6).await;
        mock.sizes.lock().insert("t1".into(), (100, 30));
        c.call(json!({ "t": "detach" }), 7).await;
        assert_eq!(mock.size("t1"), Some((100, 30)));

        // Resizing while the attach repaint has the terminal one column
        // narrower: the real size is remembered.
        c.call(json!({ "t": "attach", "th": "t1" }), 10).await;
        mock.sizes.lock().insert("t1".into(), (99, 30));
        c.send(json!({ "t": "resize", "th": "t1", "cols": 50, "rows": 30 })).await;
        c.call(json!({ "t": "detach" }), 11).await;
        assert_eq!(mock.size("t1"), Some((100, 30)));

        // Disconnecting puts it back too.
        c.call(json!({ "t": "attach", "th": "t1" }), 8).await;
        c.send(json!({ "t": "resize", "th": "t1", "cols": 40, "rows": 20 })).await;
        c.call(json!({ "t": "ping" }), 9).await;
        assert_eq!(mock.size("t1"), Some((40, 20)));
        drop(c);
        for _ in 0..100 {
            if mock.size("t1") == Some((100, 30)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(mock.size("t1"), Some((100, 30)));
        assert_eq!(mock.detached.lock().len(), 4);
        hub.stop("disabled");
    });
}

#[test]
fn pairing_survives_a_dropped_connection() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), false, now_ms());
        let (hub, addr) = start(mock.clone()).await;

        // The connection drops before the phone confirms the new key.
        let (c, w) = connect(addr, DEV, &seq(0)).await.unwrap();
        let k1 = crypto::unb64_32(w["rekey"].as_str().unwrap()).unwrap();
        drop(c);
        assert!(mock.device(DEV).unwrap().paired);
        assert_eq!(mock.device_key(DEV), Some(seq(0)));
        assert_eq!(mock.device_next_key(DEV), Some(k1));
        // Paired: no longer expires.
        mock.devices.lock()[0].created_at = now_ms() - PENDING_TTL_MS - 1000;

        // The QR code's key still works and brings the same new key again.
        let (mut c, w) = connect(addr, DEV, &seq(0)).await.unwrap();
        assert_eq!(w["rekey"].as_str(), Some(crypto::b64(&k1).as_str()));
        c.send(json!({ "t": "rekeyed" })).await;
        assert!(until(|| mock.device_key(DEV) == Some(k1)).await);
        assert_eq!(mock.device_next_key(DEV), None);
        // Another `rekeyed` changes nothing.
        c.send(json!({ "t": "rekeyed" })).await;
        assert_eq!(c.call(json!({ "t": "ping" }), 1).await["ok"], true);
        assert_eq!(mock.device_key(DEV), Some(k1));

        assert_eq!(connect(addr, DEV, &seq(0)).await.err().as_deref(), Some("bad_auth"));
        let (_c2, w2) = connect(addr, DEV, &k1).await.unwrap();
        assert!(w2["rekey"].is_null());
        hub.stop("disabled");
    });
}

#[test]
fn next_key_login_completes_the_rotation() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), false, now_ms());
        let (hub, addr) = start(mock.clone()).await;

        // Paired, but `rekeyed` never came.
        let (c, w) = connect(addr, DEV, &seq(0)).await.unwrap();
        let k1 = crypto::unb64_32(w["rekey"].as_str().unwrap()).unwrap();
        drop(c);

        // Logging in with the new key proves the phone has it.
        let (_c, w) = connect(addr, DEV, &k1).await.unwrap();
        assert!(w["rekey"].is_null());
        assert_eq!(mock.device_key(DEV), Some(k1));
        assert_eq!(mock.device_next_key(DEV), None);
        assert_eq!(connect(addr, DEV, &seq(0)).await.err().as_deref(), Some("bad_auth"));
        hub.stop("disabled");
    });
}

#[test]
fn size_changes_reach_other_phones() {
    runtime().block_on(async {
        let mock = Arc::new(Mock::default());
        mock.add(DEV, seq(0), true, now_ms());
        mock.sizes.lock().insert("t1".into(), (120, 40));
        let (hub, addr) = start(mock.clone()).await;
        let (mut a, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        let (mut b, _) = connect(addr, DEV, &seq(0)).await.unwrap();
        a.call(json!({ "t": "attach", "th": "t1" }), 1).await;
        b.call(json!({ "t": "attach", "th": "t1" }), 1).await;

        // One phone fits the terminal: the other hears it, not the first.
        a.send(json!({ "t": "resize", "th": "t1", "cols": 50, "rows": 30 })).await;
        assert_eq!(b.recv_t("size").await, json!({ "t": "size", "th": "t1", "cols": 50, "rows": 30 }));
        a.send(json!({ "t": "ping", "id": 2 })).await;
        assert_eq!(a.recv().await["t"], "res");

        // The desktop re-fits (`agent_resize`): every phone showing it hears it.
        mock.sizes.lock().insert("t1".into(), (100, 30));
        hub.on_resized("t1", (100, 30), None);
        assert_eq!(a.recv().await, json!({ "t": "size", "th": "t1", "cols": 100, "rows": 30 }));
        assert_eq!(b.recv().await, json!({ "t": "size", "th": "t1", "cols": 100, "rows": 30 }));

        // Detached: no more sizes.
        b.call(json!({ "t": "detach" }), 3).await;
        hub.on_resized("t1", (90, 30), None);
        assert_eq!(a.recv().await, json!({ "t": "size", "th": "t1", "cols": 90, "rows": 30 }));
        b.send(json!({ "t": "ping", "id": 4 })).await;
        assert_eq!(b.recv().await["t"], "res");

        // A new agent process starts (reset): its size follows.
        mock.sizes.lock().insert("t1".into(), (77, 22));
        let sink = mock.sinks.lock()[0].clone();
        assert!(sink(r#"{"type":"reset"}"#.into()));
        assert_eq!(a.recv().await, json!({ "t": "term", "th": "t1", "ev": { "type": "reset" } }));
        assert_eq!(a.recv().await, json!({ "t": "size", "th": "t1", "cols": 77, "rows": 22 }));
        hub.stop("disabled");
    });
}

#[test]
fn paths_and_helpers() {
    assert_eq!(clean_path("/").as_deref(), Some("index.html"));
    assert_eq!(clean_path("/assets/app-1.js?v=2").as_deref(), Some("assets/app-1.js"));
    assert_eq!(clean_path("/sub/").as_deref(), Some("sub/index.html"));
    assert_eq!(clean_path("/a%20b.png").as_deref(), Some("a b.png"));
    for bad in ["", "x", "/../a", "/a/../b", "/./a", "/.env", "//a", "/a\\b", "/c:/x", "/%2e%2e/a", "/%zz", "/a%00b", "/a%5cb"] {
        assert_eq!(clean_path(bad), None, "{bad}");
    }
    // RFC 6455 example.
    assert_eq!(ws_accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(mime_for("assets/x.JS"), "text/javascript; charset=utf-8");
    assert_eq!(mime_for("x.woff2"), "font/woff2");
    assert_eq!(mime_for("noext"), "application/octet-stream");
}
