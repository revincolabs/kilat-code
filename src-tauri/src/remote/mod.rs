//! Kilat Remote: watch and drive the agent threads from a phone, see
//! remote/PROTOCOL.md. `server` is the network part (independent of Tauri);
//! this module plugs it into the app: devices (records in state.json, keys
//! in the OS keychain), the agents, the app events, and the commands of the
//! desktop UI.

pub mod crypto;
pub mod server;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Listener};

use crate::accounts;
use crate::agents::{self, AgentEvent, AgentManager, SwitchReq, TermEvent};
use crate::i18n::tr;
use crate::store::{RemoteDeviceRec, Store, REMOTE_DEFAULT_PORT};
use crate::util::now_ms;
use crypto::Key;
use server::{Asset, AttachInfo, Backend, Hub, TermSink, PENDING_TTL_MS};

/// Expired pending devices are kept this long (the phone then hears
/// `expired` rather than `unknown_device`), then deleted.
const EXPIRED_KEEP_MS: i64 = 60 * 60 * 1000;
const NAME_MAX: usize = 40;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub enabled: bool,
    pub port: u16,
    pub running: bool,
    /// Why the server isn't running although enabled (e.g. port in use).
    pub error: Option<String>,
    pub hosts: Vec<String>,
    pub computer_name: String,
    pub devices: Vec<RemoteDevice>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    pub client: String,
    pub paired: bool,
    pub created_at: i64,
    pub last_seen: Option<i64>,
    /// Pending devices only.
    pub expires_at: Option<i64>,
    pub connected: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PairInfo {
    pub device_id: String,
    pub url: String,
    pub qr_svg: String,
    pub expires_at: i64,
    pub hosts: Vec<String>,
}

fn key_account(id: &str) -> String {
    format!("remote-device:{id}")
}

/// The key a device rotates to until the phone confirms it (PROTOCOL §4).
fn next_account(id: &str) -> String {
    format!("remote-device:{id}:next")
}

/// The name a phone gives itself: printable, one line, at most 40 chars.
pub fn sanitize_name(name: &str) -> String {
    let flat: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect()
}

fn sanitize_client(client: &str) -> String {
    match client {
        "android" | "ios" | "web" => client.into(),
        _ => String::new(),
    }
}

pub fn computer_name() -> String {
    hostname::get()
        .ok()
        .map(|h| h.to_string_lossy().trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "Kilat".into())
}

/// Adapters a phone can't reach (VMs, WSL, containers, VPN tunnels) go
/// after the real ones of the same kind.
fn is_virtual(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "vethernet", "virtualbox", "vbox", "vmware", "vmnet", "hyper-v", "wsl", "docker", "virbr", "veth", "br-",
        "nordlynx", "openvpn", "wireguard", "tap-windows", "protonvpn", "mullvad",
    ]
    .iter()
    .any(|p| n.contains(p))
}

/// (kind, place within the kind): private LAN 192.168/16, 10/8, 172.16/12
/// first, then Tailscale (100.64/10), then the rest.
fn host_rank(ip: Ipv4Addr) -> (u8, u8) {
    match ip.octets() {
        [192, 168, ..] => (0, 0),
        [10, ..] => (0, 1),
        [172, b, ..] if (16..32).contains(&b) => (0, 2),
        [100, b, ..] if (64..128).contains(&b) => (1, 0),
        _ => (2, 0),
    }
}

/// Addresses a phone can use to reach this computer (PROTOCOL §2).
pub fn hosts() -> Vec<String> {
    let Ok(ifs) = if_addrs::get_if_addrs() else { return vec![] };
    let mut found: Vec<((u8, u8), bool, usize, Ipv4Addr)> = vec![];
    for (i, iface) in ifs.iter().enumerate() {
        let IpAddr::V4(ip) = iface.ip() else { continue };
        if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
            continue;
        }
        use if_addrs::IfOperStatus as S;
        if matches!(iface.oper_status, S::Down | S::NotPresent | S::LowerLayerDown) {
            continue;
        }
        if found.iter().any(|f| f.3 == ip) {
            continue;
        }
        found.push((host_rank(ip), is_virtual(&iface.name) || iface.is_p2p(), i, ip));
    }
    found.sort_by_key(|f| (f.0 .0, f.1, f.0 .1, f.2));
    found.into_iter().map(|f| f.3.to_string()).collect()
}

/// QR code of `text` as a scalable SVG: dark modules on white, 4-module
/// quiet zone, no fixed pixel size.
pub fn qr_svg(text: &str) -> Option<String> {
    use qrcode::types::Color;
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let w = code.width();
    let colors = code.to_colors();
    let quiet = 4;
    let size = w + 2 * quiet;
    let mut d = String::new();
    for y in 0..w {
        let mut x = 0;
        while x < w {
            if colors[y * w + x] != Color::Dark {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && colors[y * w + x] == Color::Dark {
                x += 1;
            }
            d.push_str(&format!("M{},{}h{}v1h-{}z", start + quiet, y + quiet, x - start, x - start));
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\">\
<rect width=\"{size}\" height=\"{size}\" fill=\"#ffffff\"/><path fill=\"#000000\" d=\"{d}\"/></svg>"
    ))
}

// ---------------------------------------------------------------- backend

/// The app as the server sees it.
struct AppBackend {
    app: AppHandle,
    store: Arc<Store>,
    agents: Arc<AgentManager>,
    /// Device keys (from the keychain).
    keys: Mutex<HashMap<String, Key>>,
    /// Next keys (from the keychain); None: there is none.
    next_keys: Mutex<HashMap<String, Option<Key>>>,
    /// Pending devices whose expiry was already announced.
    expired: Mutex<HashSet<String>>,
    /// Release builds: the embedded `remote/…` web app files.
    assets: std::sync::OnceLock<HashSet<String>>,
}

impl AppBackend {
    fn emit_changed(&self) {
        let _ = self.app.emit("remote-changed", ());
    }

    fn thread_exists(&self, th: &str) -> anyhow::Result<()> {
        if !th.is_empty() && self.store.data.read().threads.iter().any(|t| t.id == th) {
            Ok(())
        } else {
            Err(anyhow::anyhow!(tr("Thread tidak ditemukan", "Thread not found")))
        }
    }

    fn store_key(&self, id: &str, key: &Key) -> anyhow::Result<()> {
        accounts::secret_set(&key_account(id), &crypto::b64(key))?;
        self.keys.lock().insert(id.into(), *key);
        Ok(())
    }

    /// Delete a device's keys (current and next).
    fn forget_key(&self, id: &str) {
        self.keys.lock().remove(id);
        self.next_keys.lock().remove(id);
        self.expired.lock().remove(id);
        accounts::secret_delete(&key_account(id));
        accounts::secret_delete(&next_account(id));
    }

    /// Change a device record; false when there is none.
    fn update_device(&self, id: &str, f: impl FnOnce(&mut RemoteDeviceRec)) -> bool {
        let found = {
            let mut d = self.store.data.write();
            match d.remote.devices.iter_mut().find(|r| r.id == id) {
                Some(r) => {
                    f(r);
                    true
                }
                None => false,
            }
        };
        if found {
            self.store.save();
        }
        found
    }

    /// Remove device records (and their keys) matching `pred`; their ids.
    fn remove_devices(&self, pred: impl Fn(&RemoteDeviceRec) -> bool) -> Vec<String> {
        let gone: Vec<String> = {
            let mut d = self.store.data.write();
            let gone = d.remote.devices.iter().filter(|r| pred(r)).map(|r| r.id.clone()).collect();
            d.remote.devices.retain(|r| !pred(r));
            gone
        };
        if !gone.is_empty() {
            self.store.save();
            for id in &gone {
                self.forget_key(id);
            }
        }
        gone
    }

    /// Announce pending devices that just expired; delete old ones.
    fn prune(&self) {
        let now = now_ms();
        let mut newly_expired = false;
        {
            let d = self.store.data.read();
            let mut seen = self.expired.lock();
            for r in d.remote.devices.iter().filter(|r| !r.paired && now > r.created_at + PENDING_TTL_MS) {
                newly_expired |= seen.insert(r.id.clone());
            }
        }
        let removed = self.remove_devices(|r| !r.paired && now > r.created_at + PENDING_TTL_MS + EXPIRED_KEEP_MS);
        if newly_expired || !removed.is_empty() {
            self.emit_changed();
        }
    }

    /// What `state` shows, except what the `agent` events already carry
    /// (thread status, limits…): projects, the thread list, accounts, models.
    fn fingerprint(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        let d = self.store.data.read();
        for p in &d.projects {
            (&p.id, &p.name, &p.path).hash(&mut h);
        }
        for t in &d.threads {
            (&t.id, &t.project_id, &t.title, t.pinned, t.archived).hash(&mut h);
        }
        for a in d.accounts.iter().filter(|a| a.provider == "claude" || a.provider == "codex") {
            (&a.id, &a.kind, &a.label, &a.email, &a.plan, a.ready, a.limited_until).hash(&mut h);
            for w in a.usage.iter().flat_map(|u| &u.windows) {
                (&w.label, w.used_percent.to_bits(), w.resets_at).hash(&mut h);
            }
        }
        d.settings.claude_models.hash(&mut h);
        h.finish()
    }
}

impl Backend for AppBackend {
    fn computer_name(&self) -> String {
        computer_name()
    }

    fn version(&self) -> String {
        self.app.package_info().version.to_string()
    }

    fn device(&self, id: &str) -> Option<RemoteDeviceRec> {
        self.store.data.read().remote.devices.iter().find(|r| r.id == id).cloned()
    }

    fn device_key(&self, id: &str) -> Option<Key> {
        if let Some(k) = self.keys.lock().get(id) {
            return Some(*k);
        }
        let key = crypto::unb64_32(&accounts::secret_get(&key_account(id))?)?;
        self.keys.lock().insert(id.into(), key);
        Some(key)
    }

    fn device_next_key(&self, id: &str) -> Option<Key> {
        if let Some(k) = self.next_keys.lock().get(id) {
            return *k;
        }
        let key = accounts::secret_get(&next_account(id)).and_then(|s| crypto::unb64_32(&s));
        self.next_keys.lock().insert(id.into(), key);
        key
    }

    fn pair_device(&self, id: &str, next: &Key) -> anyhow::Result<()> {
        accounts::secret_set(&next_account(id), &crypto::b64(next))?;
        self.next_keys.lock().insert(id.into(), Some(*next));
        self.update_device(id, |r| r.paired = true);
        Ok(())
    }

    fn promote_key(&self, id: &str) -> anyhow::Result<()> {
        let next = self.device_next_key(id).ok_or_else(|| anyhow::anyhow!("no next key"))?;
        // New key first: a crash in between leaves both entries equal, and
        // the next handshake finishes the rotation.
        self.store_key(id, &next)?;
        accounts::secret_delete(&next_account(id));
        self.next_keys.lock().insert(id.into(), None);
        Ok(())
    }

    fn device_seen(&self, id: &str, hello: Option<(&str, &str)>) {
        self.update_device(id, |r| {
            if let Some((name, client)) = hello {
                // The phone names itself once; a rename on the desktop sticks.
                let name = sanitize_name(name);
                if r.name.is_empty() && !name.is_empty() {
                    r.name = name;
                }
                let client = sanitize_client(client);
                if !client.is_empty() {
                    r.client = client;
                }
            }
            r.last_seen = Some(now_ms());
        });
    }

    fn changed(&self) {
        self.emit_changed();
    }

    fn tick(&self) -> u64 {
        self.prune();
        self.fingerprint()
    }

    fn asset(&self, path: &str) -> Asset {
        // `cfg!` rather than `#[cfg]`: both ways are compiled (and checked).
        if cfg!(debug_assertions) {
            // Debug builds read the files Vite wrote (`pnpm build:remote`).
            let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../dist/remote"));
            if !root.join("index.html").is_file() {
                return Asset::NotBuilt;
            }
            return match std::fs::read(root.join(path)) {
                Ok(bytes) => Asset::Found { bytes, mime: server::mime_for(path).into() },
                Err(_) => Asset::NotFound,
            };
        }
        // Release builds: the app's embedded assets (`dist/remote/…`). Only
        // real files: the resolver falls back to the desktop UI's index.html.
        let keys = self.assets.get_or_init(|| {
            self.app
                .asset_resolver()
                .iter()
                .map(|(k, _)| k.into_owned())
                .filter(|k| k.starts_with("/remote/"))
                .collect()
        });
        if !keys.contains("/remote/index.html") {
            return Asset::NotBuilt;
        }
        if !keys.contains(&format!("/remote/{path}")) {
            return Asset::NotFound;
        }
        match self.app.asset_resolver().get(format!("remote/{path}")) {
            Some(a) => Asset::Found { bytes: a.bytes, mime: a.mime_type },
            None => Asset::NotFound,
        }
    }

    fn state(&self) -> Value {
        let codex_models = agents::codex::models();
        let d = self.store.data.read();
        let projects: Vec<Value> = d.projects.iter().map(|p| json!({ "id": p.id, "name": p.name, "path": p.path })).collect();
        let accounts: Vec<Value> = d
            .accounts
            .iter()
            .filter(|a| a.provider == "claude" || a.provider == "codex")
            .map(|a| {
                json!({
                    "id": a.id,
                    "provider": a.provider,
                    "kind": a.kind,
                    "label": a.label,
                    "email": a.email,
                    "plan": a.plan,
                    "ready": a.ready,
                    "limitedUntil": a.limited_until,
                    "usage": a.usage,
                })
            })
            .collect();
        json!({
            "projects": projects,
            "threads": d.threads,
            "accounts": accounts,
            "claudeModels": d.settings.claude_models,
            "codexModels": codex_models,
        })
    }

    fn attach(&self, th: &str, sink: TermSink) -> anyhow::Result<AttachInfo> {
        self.thread_exists(th)?;
        // A Rust-side channel: the TermEvent JSON goes to the phone as is.
        let chan = Channel::<TermEvent>::new(move |body: InvokeResponseBody| match body {
            InvokeResponseBody::Json(json) => {
                if sink(json) {
                    Ok(())
                } else {
                    Err(tauri::Error::Io(std::io::Error::other("Kilat Remote connection closed")))
                }
            }
            InvokeResponseBody::Raw(_) => Ok(()),
        });
        let a = self.agents.attach(th, chan);
        Ok(AttachInfo { view_id: a.view_id, live: a.live })
    }

    fn detach(&self, th: &str, view_id: u64) {
        self.agents.detach(th, view_id);
    }

    fn size(&self, th: &str) -> Option<(u16, u16)> {
        self.agents.size(th)
    }

    fn resize(&self, th: &str, cols: u16, rows: u16) -> Option<(u16, u16)> {
        if self.agents.resize(th, cols, rows) {
            if let Some((c, r)) = self.agents.size(th) {
                let _ = self.app.emit("agent-resized", json!({ "threadId": th, "cols": c, "rows": r }));
            }
        }
        self.agents.size(th)
    }

    fn write(&self, th: &str, data: &str) -> anyhow::Result<()> {
        self.agents.write(th, data)
    }

    fn start(&self, th: &str, cols: u16, rows: u16) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        self.agents.start(th, cols, rows)
    }

    fn stop(&self, th: &str) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        self.agents.stop(th);
        Ok(())
    }

    fn switch(&self, req: SwitchReq) -> anyhow::Result<()> {
        self.thread_exists(&req.thread_id)?;
        self.agents.switch(req)
    }

    fn wait(&self, th: &str, until: i64) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        if until <= 0 {
            anyhow::bail!(tr("Waktu tidak valid", "Invalid time"));
        }
        self.agents.wait(th, until);
        Ok(())
    }

    fn wait_cancel(&self, th: &str) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        self.agents.cancel_wait(th);
        Ok(())
    }

    fn continue_now(&self, th: &str) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        self.agents.continue_now(th)
    }

    fn dismiss_limit(&self, th: &str) -> anyhow::Result<()> {
        self.thread_exists(th)?;
        self.agents.dismiss_limit(th);
        Ok(())
    }

    fn new_thread(&self, req: &Value) -> anyhow::Result<Value> {
        let s = |k: &str| req.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let provider = s("provider");
        if !matches!(provider.as_str(), "" | "claude" | "codex") {
            anyhow::bail!(crate::trf!("Provider tidak dikenal: {provider}", "Unknown provider: {provider}"));
        }
        let meta = crate::create_thread(
            &self.store,
            crate::NewThread {
                project_id: s("projectId"),
                worktree: false,
                provider,
                account_id: s("accountId"),
                model: s("model"),
                mode: s("mode"),
            },
        )
        .map_err(anyhow::Error::msg)?;
        // The desktop UI inserts threads it doesn't know from this event.
        let _ = self.app.emit("agent", AgentEvent::Thread { thread: meta.clone() });
        Ok(serde_json::to_value(meta)?)
    }
}

// ---------------------------------------------------------------- service

/// Kilat Remote for the whole app lifetime (Tauri state).
pub struct RemoteService {
    backend: Arc<AppBackend>,
    hub: Arc<Hub>,
    error: Mutex<Option<String>>,
    /// The port the server listens on while it runs.
    port: Mutex<Option<u16>>,
    stopped_at: Mutex<Option<Instant>>,
    /// One command at a time.
    op: Mutex<()>,
}

impl RemoteService {
    pub fn new(app: AppHandle, store: Arc<Store>, agents: Arc<AgentManager>) -> Arc<Self> {
        let backend = Arc::new(AppBackend {
            app: app.clone(),
            store,
            agents,
            keys: Mutex::new(HashMap::new()),
            next_keys: Mutex::new(HashMap::new()),
            expired: Mutex::new(HashSet::new()),
            assets: std::sync::OnceLock::new(),
        });
        let hub = Hub::new(backend.clone());
        {
            let hub = hub.clone();
            app.listen_any("agent", move |e| hub.on_agent_event(e.payload()));
        }
        {
            let hub = hub.clone();
            app.listen_any("accounts-changed", move |_| hub.request_state());
        }
        Arc::new(Self {
            backend,
            hub,
            error: Mutex::new(None),
            port: Mutex::new(None),
            stopped_at: Mutex::new(None),
            op: Mutex::new(()),
        })
    }

    fn config(&self) -> (bool, u16) {
        let d = self.backend.store.data.read();
        (d.remote.enabled, d.remote.port)
    }

    /// App start: run the server when remote control is on.
    pub fn start_if_enabled(&self) {
        let (enabled, port) = self.config();
        if enabled {
            let _g = self.op.lock();
            self.start(port);
        }
    }

    /// Run the server on `port` (restart when it runs on another one).
    fn start(&self, port: u16) -> bool {
        if self.hub.running() && *self.port.lock() == Some(port) {
            return true;
        }
        self.stop();
        // The previous listener may need a moment to close.
        let recent = self.stopped_at.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        let mut bound = server::bind(port);
        for _ in 0..10 {
            match &bound {
                Err(e) if recent && e.kind() == std::io::ErrorKind::AddrInUse => {
                    std::thread::sleep(Duration::from_millis(100));
                    bound = server::bind(port);
                }
                _ => break,
            }
        }
        match bound {
            Ok(listener) => {
                tauri::async_runtime::spawn(self.hub.serve(listener));
                *self.port.lock() = Some(port);
                *self.error.lock() = None;
                true
            }
            Err(e) => {
                *self.error.lock() = Some(crate::trf!(
                    "Port {port} tidak bisa dipakai: {e}",
                    "Port {port} can't be used: {e}"
                ));
                false
            }
        }
    }

    /// Stop the server; phones hear `bye "disabled"`.
    fn stop(&self) {
        if self.hub.running() {
            self.hub.stop("disabled");
            *self.stopped_at.lock() = Some(Instant::now());
        }
        *self.port.lock() = None;
    }

    pub fn status(&self) -> RemoteStatus {
        let connected = self.hub.connected();
        let now = now_ms();
        let r = self.backend.store.data.read().remote.clone();
        let devices = r
            .devices
            .into_iter()
            .filter(|d| d.paired || now <= d.created_at + PENDING_TTL_MS)
            .map(|d| RemoteDevice {
                expires_at: (!d.paired).then_some(d.created_at + PENDING_TTL_MS),
                connected: connected.contains(&d.id),
                id: d.id,
                name: d.name,
                client: d.client,
                paired: d.paired,
                created_at: d.created_at,
                last_seen: d.last_seen,
            })
            .collect();
        RemoteStatus {
            enabled: r.enabled,
            port: r.port,
            running: self.hub.running(),
            error: self.error.lock().clone(),
            hosts: hosts(),
            computer_name: computer_name(),
            devices,
        }
    }

    /// Turn remote control on / off, or move it to another port. A port
    /// that can't be used shows in `error` (not running).
    pub fn set(&self, enabled: bool, port: u16) -> RemoteStatus {
        let port = if port == 0 { REMOTE_DEFAULT_PORT } else { port };
        {
            let _g = self.op.lock();
            {
                let mut d = self.backend.store.data.write();
                d.remote.enabled = enabled;
                d.remote.port = port;
            }
            self.backend.store.save();
            if enabled {
                self.start(port);
            } else {
                self.stop();
                *self.error.lock() = None;
            }
        }
        self.backend.emit_changed();
        self.status()
    }

    /// "Connect a phone": turn remote control on and create the pending
    /// device (replacing an older one) shown as a QR code.
    pub fn pair(&self) -> Result<PairInfo, String> {
        let _g = self.op.lock();
        let port = {
            let mut d = self.backend.store.data.write();
            d.remote.enabled = true;
            d.remote.port
        };
        self.backend.store.save();
        if !self.start(port) {
            self.backend.emit_changed();
            return Err(self.error.lock().clone().unwrap_or_default());
        }
        let hosts = hosts();
        if hosts.is_empty() {
            self.backend.emit_changed();
            return Err(tr(
                "Komputer ini tidak terhubung ke jaringan. Sambungkan ke Wi-Fi (atau Tailscale) dulu.",
                "This computer isn't connected to a network. Connect it to Wi-Fi (or Tailscale) first.",
            )
            .into());
        }
        self.backend.remove_devices(|r| !r.paired);
        let rng_err = || tr("Gagal membuat kunci acak", "Couldn't create a random key").to_string();
        let id = crypto::hex(&crypto::random::<8>().ok_or_else(rng_err)?);
        let key: Key = crypto::random().ok_or_else(rng_err)?;
        self.backend.store_key(&id, &key).map_err(|e| {
            crate::trf!(
                "Kunci tidak bisa disimpan di keychain sistem: {e}",
                "Couldn't save the key in the system keychain: {e}"
            )
        })?;
        let now = now_ms();
        self.backend.store.data.write().remote.devices.push(RemoteDeviceRec {
            id: id.clone(),
            created_at: now,
            ..Default::default()
        });
        self.backend.store.save();
        let url = crypto::pair_url(&computer_name(), &hosts, port, &id, &key);
        let qr_svg = qr_svg(&url).ok_or_else(|| tr("Gagal membuat kode QR", "Couldn't create the QR code").to_string())?;
        self.backend.emit_changed();
        Ok(PairInfo { device_id: id, url, qr_svg, expires_at: now + PENDING_TTL_MS, hosts })
    }

    /// Remove a device: its key is deleted and its connections close
    /// (`bye "revoked"`).
    pub fn revoke(&self, id: &str) -> RemoteStatus {
        {
            let _g = self.op.lock();
            self.backend.remove_devices(|r| r.id == id);
            self.hub.close_device(id, "revoked");
        }
        self.backend.emit_changed();
        self.status()
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<RemoteStatus, String> {
        let name = sanitize_name(name);
        if name.is_empty() {
            return Err(tr("Nama tidak boleh kosong", "The name can't be empty").into());
        }
        if !self.backend.update_device(id, |r| r.name = name) {
            return Err(tr("Perangkat tidak ditemukan", "Device not found").into());
        }
        self.backend.emit_changed();
        Ok(self.status())
    }

    /// The desktop resized a thread's terminal (`agent_resize`): phones
    /// showing it hear the new size.
    pub fn size_changed(&self, thread_id: &str) {
        if let Some(size) = self.backend.agents.size(thread_id) {
            self.hub.on_resized(thread_id, size, None);
        }
    }

    /// App exit.
    pub fn shutdown(&self) {
        self.hub.stop("disabled");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(sanitize_name("  Pixel\n8\tPro  "), "Pixel 8 Pro");
        assert_eq!(sanitize_name(&"x".repeat(100)).chars().count(), NAME_MAX);
        assert_eq!(sanitize_name("\u{0007}"), "");
        assert_eq!(sanitize_client("ios"), "ios");
        assert_eq!(sanitize_client("windows"), "");
    }

    #[test]
    fn host_order() {
        let mut ips: Vec<Ipv4Addr> = ["8.8.8.8", "100.101.102.103", "172.20.1.1", "10.0.0.2", "192.168.1.5", "172.40.0.1"]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        ips.sort_by_key(|ip| host_rank(*ip));
        let order: Vec<String> = ips.iter().map(|i| i.to_string()).collect();
        assert_eq!(order, ["192.168.1.5", "10.0.0.2", "172.20.1.1", "100.101.102.103", "8.8.8.8", "172.40.0.1"]);
        assert!(is_virtual("vEthernet (WSL (Hyper-V firewall))"));
        assert!(!is_virtual("Wi-Fi"));
        assert!(!is_virtual("Tailscale"));
        // Whatever this machine has: IPv4, no loopback.
        for h in hosts() {
            let ip: Ipv4Addr = h.parse().unwrap();
            assert!(!ip.is_loopback());
        }
    }

    #[test]
    fn qr_code_svg() {
        let svg = qr_svg("http://192.168.1.5:47420/#pair=abc").unwrap();
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 "));
        // Scalable: no fixed size on the root element.
        let root = &svg[..svg.find('>').unwrap()];
        assert!(!root.contains("width") && !root.contains("height"));
        assert!(svg.contains("fill=\"#ffffff\"") && svg.contains("fill=\"#000000\""));
        // version 2 (25 modules) + 2 x 4 quiet zone
        let code = qrcode::QrCode::new(b"http://192.168.1.5:47420/#pair=abc").unwrap();
        assert!(svg.contains(&format!("viewBox=\"0 0 {0} {0}\"", code.width() + 8)));
    }
}
