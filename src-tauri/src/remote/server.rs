//! Kilat Remote server core (remote/PROTOCOL.md): one port serving the web
//! app files, `/kilat.json` and the WebSocket (handshake, then encrypted
//! JSON messages). Everything app-specific goes through [`Backend`], so this
//! part runs, and is tested, without Tauri.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch, Notify};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use super::crypto::{self, Cipher, Key, SessionKeys};
use crate::agents::SwitchReq;
use crate::i18n::tr;
use crate::store::RemoteDeviceRec;
use crate::util::now_ms;

/// Open WebSocket connections (handshaking ones included).
pub const MAX_WS: usize = 8;
/// Other open TCP connections (web app files).
const MAX_HTTP: usize = 32;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HEAD: usize = 16 * 1024;
/// Failed handshakes from one IP within BAN_WINDOW get it refused for BAN_FOR.
const BAN_FAILS: usize = 5;
const BAN_WINDOW: Duration = Duration::from_secs(60);
const BAN_FOR: Duration = Duration::from_secs(60);
pub const MAX_CLIENT_FRAME: usize = 1024 * 1024;
const PING_EVERY: Duration = Duration::from_secs(20);
const IDLE_CLOSE: Duration = Duration::from_secs(75);
/// Outgoing queue per connection; a client too slow to drain it is dropped
/// (it reconnects and gets a fresh replay).
const QUEUE_MSGS: usize = 1024;
const QUEUE_BYTES: usize = 4 * 1024 * 1024;
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// A pending (not yet used) device expires 10 minutes after it was created.
pub const PENDING_TTL_MS: i64 = 10 * 60 * 1000;
const STATE_DEBOUNCE: Duration = Duration::from_millis(300);
const TICK: Duration = Duration::from_secs(2);

const COMMON_HEADERS: &str = "X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";
const TEXT: &str = "text/plain; charset=utf-8";
const NOT_BUILT: &str = "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
<title>Kilat Remote</title><p>Kilat Remote: the remote web app isn't built. Run <code>pnpm build:remote</code> and reload this page.</p>\n";

type Ws = WebSocketStream<TcpStream>;

/// Receives the JSON of each `TermEvent` of the attached thread. Returns
/// false once the connection is gone (the view is then dropped).
pub type TermSink = Arc<dyn Fn(String) -> bool + Send + Sync>;

pub enum Asset {
    Found { bytes: Vec<u8>, mime: String },
    NotFound,
    /// The remote web app was not built into this app.
    NotBuilt,
}

pub struct AttachInfo {
    pub view_id: u64,
    pub live: bool,
}

fn unsupported() -> anyhow::Error {
    anyhow::anyhow!("not supported")
}

/// What the server needs from the app. Calls may block (keychain, files,
/// starting processes): the server makes them from blocking threads where
/// that matters.
pub trait Backend: Send + Sync + 'static {
    fn computer_name(&self) -> String;
    fn version(&self) -> String;

    // ---- devices (records in state.json, keys in the OS keychain)
    fn device(&self, id: &str) -> Option<RemoteDeviceRec>;
    fn device_key(&self, id: &str) -> Option<Key>;
    /// The key the device rotates to, until the phone confirms it has it
    /// (PROTOCOL §4, key rotation).
    fn device_next_key(&self, id: &str) -> Option<Key>;
    /// First use of a pending device: store its next key, mark it paired.
    fn pair_device(&self, id: &str, next: &Key) -> anyhow::Result<()>;
    /// The phone has the next key: it becomes the device key, the old key
    /// is deleted.
    fn promote_key(&self, id: &str) -> anyhow::Result<()>;
    /// A connection of the device opened (with the name / client it sent)
    /// or closed (None).
    fn device_seen(&self, id: &str, hello: Option<(&str, &str)>);
    /// Status, devices or connections changed.
    fn changed(&self);
    /// Every ~2 s while the server runs: housekeeping, and a fingerprint of
    /// what `state` shows (a change sends `state` again).
    fn tick(&self) -> u64 {
        0
    }

    // ---- web app files; `path` is already cleaned (no leading slash)
    fn asset(&self, _path: &str) -> Asset {
        Asset::NotBuilt
    }

    // ---- the app
    /// `RemoteState` (PROTOCOL §5) without the `t` field.
    fn state(&self) -> Value;
    fn attach(&self, _th: &str, _sink: TermSink) -> anyhow::Result<AttachInfo> {
        Err(unsupported())
    }
    fn detach(&self, _th: &str, _view_id: u64) {}
    /// Size of the thread's terminal while its agent runs.
    fn size(&self, _th: &str) -> Option<(u16, u16)> {
        None
    }
    /// Resize the running agent's terminal; returns its size afterwards.
    fn resize(&self, _th: &str, _cols: u16, _rows: u16) -> Option<(u16, u16)> {
        None
    }
    fn write(&self, _th: &str, _data: &str) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn start(&self, _th: &str, _cols: u16, _rows: u16) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn stop(&self, _th: &str) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn switch(&self, _req: SwitchReq) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn wait(&self, _th: &str, _until: i64) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn wait_cancel(&self, _th: &str) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn continue_now(&self, _th: &str) -> anyhow::Result<()> {
        Err(unsupported())
    }
    fn dismiss_limit(&self, _th: &str) -> anyhow::Result<()> {
        Err(unsupported())
    }
    /// `newThread` message -> the new `ThreadMeta`.
    fn new_thread(&self, _req: &Value) -> anyhow::Result<Value> {
        Err(unsupported())
    }
}

// ------------------------------------------------------------ connections

enum Out {
    Msg(String),
    Bye(&'static str),
}

/// An authenticated connection, as the rest of the server sees it.
struct Conn {
    id: u64,
    device: String,
    tx: mpsc::Sender<Out>,
    queued: AtomicUsize,
    close: watch::Sender<bool>,
    /// The thread it shows (for `size` messages).
    attached: Mutex<Option<String>>,
}

impl Conn {
    /// Queue a message (plaintext JSON). False when the connection is gone
    /// or could not keep up (it is closed then).
    fn push(&self, msg: String) -> bool {
        if *self.close.borrow() {
            return false;
        }
        let n = msg.len();
        if self.queued.fetch_add(n, Ordering::SeqCst) + n > QUEUE_BYTES {
            self.shut();
            return false;
        }
        if self.tx.try_send(Out::Msg(msg)).is_err() {
            self.shut();
            return false;
        }
        true
    }

    /// Say why and close.
    fn bye(&self, reason: &'static str) {
        if self.tx.try_send(Out::Bye(reason)).is_err() {
            self.shut();
        }
    }

    fn shut(&self) {
        self.close.send_replace(true);
    }
}

/// Counts an open connection while alive.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(counter: &Arc<AtomicUsize>, max: usize) -> Option<Slot> {
        if counter.fetch_add(1, Ordering::SeqCst) >= max {
            counter.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(counter.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct IpFails {
    recent: VecDeque<Instant>,
    banned_until: Option<Instant>,
}

/// The thread a connection shows, and the terminal size to put back.
struct Attachment {
    th: String,
    view_id: u64,
    active: Arc<AtomicBool>,
    /// Size before the phone's first resize. Some(None): nothing to restore
    /// (the agent was not running, or the phone started it).
    before: Option<Option<(u16, u16)>>,
    /// The size the phone set last.
    mine: Option<(u16, u16)>,
    /// The size when the phone attached (attaching repaints the agent by
    /// shrinking its terminal one column for a moment).
    at_attach: Option<(u16, u16)>,
}

/// What a connection's reader keeps.
struct ConnState {
    att: Option<Attachment>,
    /// The key sent as `rekey` in `welcome`, until the phone says `rekeyed`.
    rekey: Option<Key>,
}

struct Authed {
    device: String,
    keys: SessionKeys,
    rekey: Option<Key>,
    name: String,
    client: String,
}

enum Fail {
    /// Tell the client (`err`) and close.
    Code(&'static str),
    /// The connection broke.
    Gone,
}

struct Verified {
    device: String,
    key: Key,
    rekey: Option<Key>,
}

// -------------------------------------------------------------------- hub

pub struct Hub {
    backend: Arc<dyn Backend>,
    conns: Mutex<HashMap<u64, Arc<Conn>>>,
    tcp_open: Arc<AtomicUsize>,
    ws_open: Arc<AtomicUsize>,
    fails: Mutex<HashMap<IpAddr, IpFails>>,
    /// Device checks and pairing happen one at a time (a pending device
    /// must be paired exactly once).
    auth_lock: Mutex<()>,
    state_dirty: AtomicBool,
    state_wake: Notify,
    seq: AtomicU64,
    /// Set while the server runs; `true` stops it.
    server: Mutex<Option<watch::Sender<bool>>>,
}

/// Bind the server socket (all interfaces). `KILAT_REMOTE_BIND` (e.g.
/// `127.0.0.1`) narrows it, for tests that shouldn't open the firewall.
pub fn bind(port: u16) -> std::io::Result<std::net::TcpListener> {
    let addr = std::env::var("KILAT_REMOTE_BIND").ok().filter(|a| !a.trim().is_empty()).unwrap_or_else(|| "0.0.0.0".into());
    let l = std::net::TcpListener::bind((addr.trim(), port))?;
    l.set_nonblocking(true)?;
    Ok(l)
}

async fn stopped(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|v| *v).await;
}

impl Hub {
    pub fn new(backend: Arc<dyn Backend>) -> Arc<Self> {
        Arc::new(Self {
            backend,
            conns: Mutex::new(HashMap::new()),
            tcp_open: Arc::new(AtomicUsize::new(0)),
            ws_open: Arc::new(AtomicUsize::new(0)),
            fails: Mutex::new(HashMap::new()),
            auth_lock: Mutex::new(()),
            state_dirty: AtomicBool::new(false),
            state_wake: Notify::new(),
            seq: AtomicU64::new(1),
            server: Mutex::new(None),
        })
    }

    /// The server on `listener`; spawn the returned future on a tokio
    /// runtime. Runs until [`Hub::stop`].
    pub fn serve(self: &Arc<Self>, listener: std::net::TcpListener) -> impl Future<Output = ()> + Send + 'static {
        let (tx, rx) = watch::channel(false);
        if let Some(old) = self.server.lock().replace(tx) {
            old.send_replace(true);
        }
        let hub = self.clone();
        async move { hub.accept_loop(listener, rx).await }
    }

    pub fn running(&self) -> bool {
        self.server.lock().is_some()
    }

    /// Stop listening and close every connection with `bye <reason>`.
    pub fn stop(&self, reason: &'static str) {
        if let Some(tx) = self.server.lock().take() {
            tx.send_replace(true);
        }
        for c in self.conns.lock().values() {
            c.bye(reason);
        }
    }

    /// Devices with an open (authenticated) connection.
    pub fn connected(&self) -> HashSet<String> {
        self.conns.lock().values().map(|c| c.device.clone()).collect()
    }

    /// Close the connections of a device (`bye <reason>`).
    pub fn close_device(&self, id: &str, reason: &'static str) {
        for c in self.conns.lock().values().filter(|c| c.device == id) {
            c.bye(reason);
        }
    }

    /// Send `state` again (debounced).
    pub fn request_state(&self) {
        self.state_dirty.store(true, Ordering::SeqCst);
        self.state_wake.notify_one();
    }

    /// An `agent` app event (`AgentEvent` JSON): forward thread changes and
    /// alerts.
    pub fn on_agent_event(&self, payload: &str) {
        if self.conns.lock().is_empty() {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(payload) else { return };
        let msg = match v["type"].as_str() {
            Some("thread") => json!({ "t": "thread", "thread": v["thread"] }),
            Some("alert") => json!({
                "t": "alert",
                "threadId": v["threadId"],
                "kind": v["kind"],
                "message": v["message"],
            }),
            _ => return,
        };
        self.broadcast(&msg.to_string());
    }

    fn broadcast(&self, msg: &str) {
        let conns: Vec<Arc<Conn>> = self.conns.lock().values().cloned().collect();
        for c in conns {
            c.push(msg.to_string());
        }
    }

    fn state_msg(&self) -> String {
        let mut v = self.backend.state();
        if let Value::Object(m) = &mut v {
            m.insert("t".into(), "state".into());
        }
        v.to_string()
    }

    // ------------------------------------------------------- accept loop

    async fn accept_loop(self: Arc<Self>, listener: std::net::TcpListener, mut shutdown: watch::Receiver<bool>) {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[kilat] remote: listener failed: {e}");
                return;
            }
        };
        tokio::spawn(self.clone().background(shutdown.clone()));
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = stopped(&mut shutdown) => break,
            };
            let (stream, addr) = match accepted {
                Ok(x) => x,
                Err(_) => {
                    // Out of sockets or similar: don't spin.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let ip = addr.ip();
            if self.banned(ip) {
                continue; // dropping the stream refuses it
            }
            let Some(slot) = Slot::take(&self.tcp_open, MAX_WS + MAX_HTTP) else { continue };
            let hub = self.clone();
            let sd = shutdown.clone();
            tokio::spawn(async move {
                let _slot = slot;
                hub.handle(stream, ip, sd).await;
            });
        }
    }

    /// Debounced `state` and the periodic check for changes the app does
    /// not announce (threads created / renamed / deleted in the desktop UI…).
    async fn background(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last: Option<u64> = None;
        loop {
            tokio::select! {
                _ = stopped(&mut shutdown) => break,
                _ = self.state_wake.notified() => {
                    tokio::time::sleep(STATE_DEBOUNCE).await;
                    if self.state_dirty.swap(false, Ordering::SeqCst) && !self.conns.lock().is_empty() {
                        let hub = self.clone();
                        if let Ok(msg) = tokio::task::spawn_blocking(move || hub.state_msg()).await {
                            self.broadcast(&msg);
                        }
                    }
                }
                _ = tick.tick() => {
                    let b = self.backend.clone();
                    if let Ok(fp) = tokio::task::spawn_blocking(move || b.tick()).await {
                        if last.is_some_and(|l| l != fp) {
                            self.request_state();
                        }
                        last = Some(fp);
                    }
                }
            }
        }
    }

    fn banned(&self, ip: IpAddr) -> bool {
        self.fails.lock().get(&ip).and_then(|f| f.banned_until).is_some_and(|u| u > Instant::now())
    }

    /// A failed handshake from `ip`.
    fn fail(&self, ip: IpAddr) {
        let now = Instant::now();
        let mut map = self.fails.lock();
        if map.len() > 4096 {
            map.retain(|_, f| f.banned_until.is_some_and(|u| u > now) || f.recent.back().is_some_and(|t| now - *t < BAN_WINDOW));
        }
        let f = map.entry(ip).or_default();
        while f.recent.front().is_some_and(|t| now - *t >= BAN_WINDOW) {
            f.recent.pop_front();
        }
        f.recent.push_back(now);
        if f.recent.len() >= BAN_FAILS {
            f.recent.clear();
            f.banned_until = Some(now + BAN_FOR);
        }
    }

    // -------------------------------------------------------------- HTTP

    async fn handle(self: Arc<Self>, mut stream: TcpStream, ip: IpAddr, shutdown: watch::Receiver<bool>) {
        let _ = stream.set_nodelay(true);
        let Ok(Some(head)) = timeout(HTTP_TIMEOUT, read_head(&mut stream)).await else { return };
        let path = head.path.split(['?', '#']).next().unwrap_or("").to_string();
        let upgrade = head.header("upgrade").is_some_and(|u| u.trim().eq_ignore_ascii_case("websocket"));
        if path == "/ws" && upgrade && head.method == "GET" {
            if let Some(ws) = upgrade_ws(stream, head).await {
                self.session(ws, ip, shutdown).await;
            }
        } else {
            let _ = timeout(HTTP_TIMEOUT * 3, self.http(&mut stream, &head, &path)).await;
        }
    }

    async fn http(&self, stream: &mut TcpStream, head: &Head, path: &str) {
        let head_only = head.method == "HEAD";
        if head.method != "GET" && !head_only {
            return respond(stream, "405 Method Not Allowed", TEXT, b"Method not allowed\n", &[("Allow", "GET, HEAD")], false).await;
        }
        if path == "/kilat.json" {
            // No secrets; lets a client (any origin) check it reached Kilat.
            let extra = [("Cache-Control", "no-store"), ("Access-Control-Allow-Origin", "*")];
            return respond(stream, "200 OK", "application/json", br#"{"app":"kilat-code","proto":1}"#, &extra, head_only).await;
        }
        if path == "/ws" {
            return respond(stream, "426 Upgrade Required", TEXT, b"WebSocket only\n", &[("Upgrade", "websocket")], head_only).await;
        }
        let Some(rel) = clean_path(path) else {
            return respond(stream, "404 Not Found", TEXT, b"Not found\n", &[], head_only).await;
        };
        let b = self.backend.clone();
        let r = rel.clone();
        let asset = tokio::task::spawn_blocking(move || b.asset(&r)).await.unwrap_or(Asset::NotFound);
        match asset {
            Asset::Found { bytes, mime } => {
                let cache = if rel.ends_with(".html") { "no-store" } else { "no-cache" };
                respond(stream, "200 OK", &mime, &bytes, &[("Cache-Control", cache)], head_only).await
            }
            Asset::NotFound => respond(stream, "404 Not Found", TEXT, b"Not found\n", &[], head_only).await,
            Asset::NotBuilt => {
                let extra = [("Cache-Control", "no-store")];
                respond(stream, "503 Service Unavailable", "text/html; charset=utf-8", NOT_BUILT.as_bytes(), &extra, head_only).await
            }
        }
    }

    // --------------------------------------------------------- WebSocket

    async fn session(self: Arc<Self>, mut ws: Ws, ip: IpAddr, mut shutdown: watch::Receiver<bool>) {
        let Some(_slot) = Slot::take(&self.ws_open, MAX_WS) else {
            let _ = send_json(&mut ws, &json!({ "t": "err", "code": "busy" })).await;
            let _ = timeout(Duration::from_secs(2), ws.close(None)).await;
            return;
        };
        let result = tokio::select! {
            r = timeout(HANDSHAKE_TIMEOUT, self.handshake(&mut ws)) => r,
            _ = stopped(&mut shutdown) => return,
        };
        let authed = match result {
            Ok(Ok(a)) => a,
            Ok(Err(Fail::Code(code))) => {
                if code != "busy" {
                    self.fail(ip);
                }
                let _ = send_json(&mut ws, &json!({ "t": "err", "code": code })).await;
                let _ = timeout(Duration::from_secs(2), ws.close(None)).await;
                return;
            }
            Ok(Err(Fail::Gone)) => return,
            Err(_) => {
                self.fail(ip);
                return;
            }
        };
        self.run(ws, authed, shutdown).await;
    }

    async fn handshake(self: &Arc<Self>, ws: &mut Ws) -> Result<Authed, Fail> {
        let ns: [u8; 32] = crypto::random().ok_or(Fail::Code("busy"))?;
        send_json(ws, &json!({ "t": "hello", "proto": 1, "ns": crypto::b64(&ns) })).await.map_err(|_| Fail::Gone)?;
        let text = next_text(ws).await.ok_or(Fail::Gone)?;
        let auth: Value = serde_json::from_str(&text).map_err(|_| Fail::Code("bad_auth"))?;
        let s = |k: &str| auth.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        if s("t") != "auth" {
            return Err(Fail::Code("bad_auth"));
        }
        let dev = s("dev");
        let nc = crypto::unb64_32(&s("nc")).ok_or(Fail::Code("bad_auth"))?;
        let mac = crypto::unb64(&s("mac")).ok_or(Fail::Code("bad_auth"))?;
        let hub = self.clone();
        let v = tokio::task::spawn_blocking(move || hub.verify(&dev, &ns, &nc, &mac))
            .await
            .map_err(|_| Fail::Code("busy"))?
            .map_err(Fail::Code)?;
        let ok = crypto::mac(&v.key, crypto::AUTH_S, &ns, &nc);
        send_json(ws, &json!({ "t": "ok", "mac": crypto::b64(&ok) })).await.map_err(|_| Fail::Gone)?;
        Ok(Authed {
            device: v.device,
            keys: crypto::session_keys(&v.key, &ns, &nc),
            rekey: v.rekey,
            name: s("name"),
            client: s("client"),
        })
    }

    /// Check the device and its mac against its key, then its next key
    /// (PROTOCOL §4, key rotation):
    /// * first use of a pending device: create the next key, mark the device
    ///   paired, send the next key as `rekey`;
    /// * the current key while a next key waits: send the same `rekey` again
    ///   (the phone lost the connection before it confirmed);
    /// * the next key: the phone has it, it becomes the device key.
    fn verify(&self, dev: &str, ns: &[u8; 32], nc: &[u8; 32], mac: &[u8]) -> Result<Verified, &'static str> {
        let _g = self.auth_lock.lock();
        let rec = self.backend.device(dev).ok_or("unknown_device")?;
        if !rec.paired && now_ms() > rec.created_at + PENDING_TTL_MS {
            return Err("expired");
        }
        let current = self.backend.device_key(dev);
        let next = self.backend.device_next_key(dev);
        let valid = |k: &Option<Key>| k.as_ref().is_some_and(|k| crypto::verify(k, crypto::AUTH_C, ns, nc, mac));
        if let (true, Some(key)) = (valid(&current), current) {
            let rekey = if rec.paired {
                next // None once the rotation is done
            } else {
                let fresh: Key = crypto::random().ok_or("busy")?;
                if let Err(e) = self.backend.pair_device(dev, &fresh) {
                    eprintln!("[kilat] remote: pairing {dev} failed: {e}");
                    return Err("busy");
                }
                Some(fresh)
            };
            return Ok(Verified { device: dev.into(), key, rekey });
        }
        if let (true, Some(key)) = (valid(&next), next) {
            if let Err(e) = self.backend.promote_key(dev) {
                eprintln!("[kilat] remote: key rotation of {dev} failed: {e}");
            }
            return Ok(Verified { device: dev.into(), key, rekey: None });
        }
        if current.is_none() && next.is_none() {
            return Err("unknown_device");
        }
        Err("bad_auth")
    }

    /// The phone stored the `rekey` it got (`rekeyed`).
    fn confirm_rekey(&self, dev: &str, key: &Key) {
        let _g = self.auth_lock.lock();
        if self.backend.device_next_key(dev) == Some(*key) {
            if let Err(e) = self.backend.promote_key(dev) {
                eprintln!("[kilat] remote: key rotation of {dev} failed: {e}");
            }
        }
    }

    /// The PTY size of `th` changed: tell the connections showing it,
    /// except the one that changed it.
    pub fn on_resized(&self, th: &str, size: (u16, u16), except: Option<u64>) {
        let msg = size_msg(th, size);
        for c in self.conns.lock().values() {
            if Some(c.id) != except && c.attached.lock().as_deref() == Some(th) {
                c.push(msg.clone());
            }
        }
    }

    /// An authenticated connection, until it closes.
    async fn run(self: Arc<Self>, ws: Ws, a: Authed, shutdown: watch::Receiver<bool>) {
        let (close_tx, close_rx) = watch::channel(false);
        let (tx, rx) = mpsc::channel(QUEUE_MSGS);
        let conn = Arc::new(Conn {
            id: self.seq.fetch_add(1, Ordering::SeqCst),
            device: a.device.clone(),
            tx,
            queued: AtomicUsize::new(0),
            close: close_tx,
            attached: Mutex::new(None),
        });
        let welcome = json!({
            "t": "welcome",
            "name": self.backend.computer_name(),
            "version": self.backend.version(),
            "os": std::env::consts::OS,
            "rekey": a.rekey.map(|k| crypto::b64(&k)),
        });
        conn.push(welcome.to_string());
        let hub = self.clone();
        if let Ok(state) = tokio::task::spawn_blocking(move || hub.state_msg()).await {
            conn.push(state);
        }
        {
            let mut conns = self.conns.lock();
            if *shutdown.borrow() {
                return; // remote control was turned off meanwhile
            }
            conns.insert(conn.id, conn.clone());
        }
        // Removed while it was connecting.
        if self.backend.device(&a.device).is_none() {
            conn.bye("revoked");
        }
        {
            let (b, dev, name, client) = (self.backend.clone(), a.device.clone(), a.name, a.client);
            let _ = tokio::task::spawn_blocking(move || {
                b.device_seen(&dev, Some((&name, &client)));
                b.changed();
            })
            .await;
        }

        let (sink, stream) = ws.split();
        let writer = tokio::spawn(write_loop(sink, rx, Cipher::new(&a.keys.s2c), conn.clone(), close_rx.clone()));
        let st = ConnState { att: None, rekey: a.rekey };
        self.read_loop(stream, Cipher::new(&a.keys.c2s), &conn, st, close_rx).await;
        conn.shut();
        let _ = writer.await;
        self.conns.lock().remove(&conn.id);
        let (b, dev) = (self.backend.clone(), a.device);
        let _ = tokio::task::spawn_blocking(move || {
            b.device_seen(&dev, None);
            b.changed();
        })
        .await;
    }

    async fn read_loop(
        self: &Arc<Self>,
        mut stream: SplitStream<Ws>,
        mut open: Cipher,
        conn: &Arc<Conn>,
        mut st: ConnState,
        mut close: watch::Receiver<bool>,
    ) {
        loop {
            let frame = tokio::select! {
                f = timeout(IDLE_CLOSE, stream.next()) => f,
                _ = stopped(&mut close) => break,
            };
            // Silence, end of stream, a protocol error or a too large frame.
            let Ok(Some(Ok(msg))) = frame else { break };
            match msg {
                Message::Text(t) => {
                    let Some(plain) = open.open(t.as_str()) else { break };
                    if let Ok(v) = serde_json::from_slice::<Value>(&plain) {
                        self.on_message(conn, &mut st, v);
                    }
                }
                Message::Binary(_) | Message::Close(_) => break,
                _ => {} // ping / pong: the client is alive
            }
        }
        if let Some(a) = st.att.take() {
            self.release(conn, a);
        }
    }

    // ---------------------------------------------------------- requests

    fn on_message(self: &Arc<Self>, conn: &Arc<Conn>, st: &mut ConnState, v: Value) {
        let att = &mut st.att;
        let t = str_of(&v, "t");
        let id = v.get("id").filter(|x| !x.is_null()).cloned();
        let th = str_of(&v, "th");
        let done = |r: anyhow::Result<()>| r.map(|_| Value::Null);
        match t.as_str() {
            "ping" => reply(conn, &id, Ok(json!({}))),
            "rekeyed" => {
                if let Some(key) = st.rekey.take() {
                    let hub = self.clone();
                    let dev = conn.device.clone();
                    tokio::task::spawn_blocking(move || hub.confirm_rekey(&dev, &key));
                }
            }
            "attach" => {
                let r = self.attach(conn, att, &th);
                reply(conn, &id, r);
            }
            "detach" => {
                if let Some(a) = att.take() {
                    self.release(conn, a);
                }
                reply(conn, &id, Ok(Value::Null));
            }
            "input" => {
                let r = self.backend.write(&th, &str_of(&v, "data"));
                reply(conn, &id, done(r));
            }
            "resize" => {
                self.resize(conn, att, &th, u16_of(&v, "cols"), u16_of(&v, "rows"));
                reply(conn, &id, Ok(Value::Null));
            }
            "start" => {
                if let Some(a) = att.as_mut().filter(|a| a.th == th) {
                    if a.before.is_none() && self.backend.size(&th).is_none() {
                        a.before = Some(None); // started at the phone's size
                    }
                }
                let (cols, rows) = (u16_of(&v, "cols"), u16_of(&v, "rows"));
                let (cols, rows) = if cols == 0 || rows == 0 { (80, 24) } else { (cols.min(500), rows.min(300)) };
                self.blocking(conn, id, move |b| b.start(&th, cols, rows).map(|_| Value::Null));
            }
            "stop" => self.blocking(conn, id, move |b| b.stop(&th).map(|_| Value::Null)),
            "switch" => match serde_json::from_value::<SwitchReq>(v["req"].clone()) {
                Ok(req) => self.blocking(conn, id, move |b| b.switch(req).map(|_| Value::Null)),
                Err(_) => reply(conn, &id, Err(anyhow::anyhow!(tr("Permintaan tidak valid", "Invalid request")))),
            },
            "wait" => {
                let until = v["until"].as_i64().or_else(|| v["until"].as_f64().map(|f| f as i64)).unwrap_or(0);
                self.blocking(conn, id, move |b| b.wait(&th, until).map(|_| Value::Null));
            }
            "waitCancel" => self.blocking(conn, id, move |b| b.wait_cancel(&th).map(|_| Value::Null)),
            "continue" => self.blocking(conn, id, move |b| b.continue_now(&th).map(|_| Value::Null)),
            "dismissLimit" => self.blocking(conn, id, move |b| b.dismiss_limit(&th).map(|_| Value::Null)),
            "newThread" => self.blocking(conn, id, move |b| b.new_thread(&v)),
            _ => {} // unknown: ignored (forward compatibility)
        }
    }

    /// Run a backend call off the async threads, answer when it is done.
    fn blocking(&self, conn: &Arc<Conn>, id: Option<Value>, f: impl FnOnce(&dyn Backend) -> anyhow::Result<Value> + Send + 'static) {
        let b = self.backend.clone();
        let conn = conn.clone();
        tokio::spawn(async move {
            let r = tokio::task::spawn_blocking(move || f(&*b))
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
            reply(&conn, &id, r);
        });
    }

    fn attach(self: &Arc<Self>, conn: &Arc<Conn>, att: &mut Option<Attachment>, th: &str) -> anyhow::Result<Value> {
        if let Some(a) = att.take() {
            self.release(conn, a);
        }
        let active = Arc::new(AtomicBool::new(true));
        let sink: TermSink = {
            let active = active.clone();
            let weak = Arc::downgrade(conn);
            let hub = Arc::downgrade(self);
            let th = th.to_string();
            let th_json = serde_json::to_string(&th)?;
            Arc::new(move |ev: String| {
                if !active.load(Ordering::SeqCst) {
                    return false;
                }
                let Some(c) = weak.upgrade() else { return false };
                let reset = ev == RESET_EVENT;
                if !c.push(format!("{{\"t\":\"term\",\"th\":{th_json},\"ev\":{ev}}}")) {
                    return false;
                }
                // A (re)attach or a new agent process: the PTY size now.
                if reset {
                    if let Some(size) = hub.upgrade().and_then(|h| h.backend.size(&th)) {
                        return c.push(size_msg(&th, size));
                    }
                }
                true
            })
        };
        let size = self.backend.size(th);
        let info = self.backend.attach(th, sink)?;
        let size = if info.live { size.or_else(|| self.backend.size(th)) } else { None };
        let (cols, rows) = size.unwrap_or((0, 0));
        *att = Some(Attachment { th: th.into(), view_id: info.view_id, active, before: None, mine: None, at_attach: size });
        *conn.attached.lock() = Some(th.into());
        Ok(json!({ "live": info.live, "cols": cols, "rows": rows }))
    }

    /// Stop streaming a thread; put the terminal size back when it is still
    /// the phone's.
    fn release(&self, conn: &Conn, a: Attachment) {
        a.active.store(false, Ordering::SeqCst);
        *conn.attached.lock() = None;
        self.backend.detach(&a.th, a.view_id);
        if let (Some(Some(before)), Some(mine)) = (a.before, a.mine) {
            if before != mine && self.backend.size(&a.th) == Some(mine) {
                if let Some(size) = self.backend.resize(&a.th, before.0, before.1) {
                    self.on_resized(&a.th, size, Some(conn.id));
                }
            }
        }
    }

    fn resize(&self, conn: &Conn, att: &mut Option<Attachment>, th: &str, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(20, 500), rows.clamp(5, 300));
        let current = self.backend.size(th);
        let tracked = att.as_mut().filter(|a| a.th == th);
        if let Some(a) = tracked {
            if a.before.is_none() && current.is_some() {
                // Not the one-column-narrower size of the attach repaint.
                let repainting = a.at_attach.zip(current).is_some_and(|((c, r), cur)| cur == (c.saturating_sub(1), r));
                a.before = Some(if repainting { a.at_attach } else { current });
            }
        }
        let after = self.backend.resize(th, cols, rows);
        if let Some(a) = att.as_mut().filter(|a| a.th == th) {
            if after.is_some() {
                a.mine = after;
            }
        }
        if let Some(size) = after.filter(|s| Some(*s) != current) {
            self.on_resized(th, size, Some(conn.id));
        }
    }
}

/// `TermEvent::Reset` as JSON.
const RESET_EVENT: &str = r#"{"type":"reset"}"#;

fn size_msg(th: &str, (cols, rows): (u16, u16)) -> String {
    json!({ "t": "size", "th": th, "cols": cols, "rows": rows }).to_string()
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn u16_of(v: &Value, k: &str) -> u16 {
    let n = v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64)));
    n.unwrap_or(0).min(u16::MAX as u64) as u16
}

fn reply(conn: &Conn, id: &Option<Value>, r: anyhow::Result<Value>) {
    let Some(id) = id else { return };
    let msg = match r {
        Ok(data) => json!({ "t": "res", "id": id, "ok": true, "data": data }),
        Err(e) => json!({ "t": "res", "id": id, "ok": false, "error": e.to_string() }),
    };
    conn.push(msg.to_string());
}

/// Encrypt and send the queue; ping the client every 20 s.
async fn write_loop(mut sink: SplitSink<Ws, Message>, mut rx: mpsc::Receiver<Out>, mut seal: Cipher, conn: Arc<Conn>, mut close: watch::Receiver<bool>) {
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let item = tokio::select! {
            biased;
            _ = stopped(&mut close) => break,
            m = rx.recv() => match m {
                Some(m) => m,
                None => break,
            },
            _ = ping.tick() => {
                match timeout(SEND_TIMEOUT, sink.send(Message::Ping(Default::default()))).await {
                    Ok(Ok(())) => continue,
                    _ => break,
                }
            }
        };
        match item {
            Out::Msg(text) => {
                conn.queued.fetch_sub(text.len(), Ordering::SeqCst);
                let frame = seal.seal(text.as_bytes());
                drop(text);
                if !matches!(timeout(SEND_TIMEOUT, sink.send(Message::text(frame))).await, Ok(Ok(()))) {
                    break;
                }
            }
            Out::Bye(reason) => {
                let frame = seal.seal(json!({ "t": "bye", "reason": reason }).to_string().as_bytes());
                let _ = timeout(Duration::from_secs(5), sink.send(Message::text(frame))).await;
                let _ = timeout(Duration::from_secs(2), sink.close()).await;
                break;
            }
        }
    }
    conn.shut();
}

async fn send_json(ws: &mut Ws, v: &Value) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    ws.send(Message::text(v.to_string())).await
}

async fn next_text(ws: &mut Ws) -> Option<String> {
    loop {
        match ws.next().await? {
            Ok(Message::Text(t)) => return Some(t.as_str().to_string()),
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            _ => return None,
        }
    }
}

// ------------------------------------------------------------------- HTTP

struct Head {
    method: String,
    path: String,
    /// Names lowercased.
    headers: Vec<(String, String)>,
    /// Bytes read past the head (a client may send its first frame early).
    rest: Vec<u8>,
}

impl Head {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

async fn read_head(stream: &mut TcpStream) -> Option<Head> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut headers);
        match req.parse(&buf) {
            Ok(httparse::Status::Complete(len)) => {
                return Some(Head {
                    method: req.method?.to_string(),
                    path: req.path?.to_string(),
                    headers: req
                        .headers
                        .iter()
                        .map(|h| (h.name.to_ascii_lowercase(), String::from_utf8_lossy(h.value).into_owned()))
                        .collect(),
                    rest: buf[len..].to_vec(),
                });
            }
            Ok(httparse::Status::Partial) if buf.len() <= MAX_HEAD => {}
            _ => return None,
        }
    }
}

async fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8], extra: &[(&str, &str)], head_only: bool) {
    let mut h = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{COMMON_HEADERS}Connection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    let _ = stream.write_all(h.as_bytes()).await;
    if !head_only {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

/// `Sec-WebSocket-Accept` for a client's `Sec-WebSocket-Key` (RFC 6455).
pub fn ws_accept(key: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(key.trim().as_bytes());
    h.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    crypto::b64(&h.finalize())
}

async fn upgrade_ws(mut stream: TcpStream, head: Head) -> Option<Ws> {
    let version_ok = head.header("sec-websocket-version").is_some_and(|v| v.trim() == "13");
    let Some(key) = head.header("sec-websocket-key").filter(|_| version_ok) else {
        respond(&mut stream, "426 Upgrade Required", TEXT, b"WebSocket version 13 required\n", &[("Sec-WebSocket-Version", "13")], false).await;
        return None;
    };
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n{COMMON_HEADERS}\r\n",
        ws_accept(key)
    );
    timeout(HTTP_TIMEOUT, stream.write_all(resp.as_bytes())).await.ok()?.ok()?;
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(MAX_CLIENT_FRAME))
        .max_frame_size(Some(MAX_CLIENT_FRAME));
    Some(WebSocketStream::from_partially_read(stream, head.rest, Role::Server, Some(cfg)).await)
}

/// URL path -> file path inside the web app (no leading slash), or None
/// when it tries to leave it or names a hidden file.
pub fn clean_path(raw: &str) -> Option<String> {
    let raw = raw.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(raw)?;
    let rel = decoded.strip_prefix('/')?;
    let rel = if rel.is_empty() || rel.ends_with('/') { format!("{rel}index.html") } else { rel.to_string() };
    let bad = |seg: &str| seg.is_empty() || seg.starts_with('.') || seg.chars().any(|c| c == '\\' || c == ':' || c.is_control());
    if rel.split('/').any(bad) {
        return None;
    }
    Some(rel)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => TEXT,
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests;
