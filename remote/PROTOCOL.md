# Kilat Remote — protocol v1

Kilat Remote lets a phone watch and drive the agent threads of Kilat Code
running on a computer. The computer (the **desktop**) runs a small server
while remote control is on; the phone (the **client**) is either

* the web app served by the desktop itself (scan the QR code with the phone
  camera, it opens in the browser), or
* the native app "Kilat Remote" (Android `.apk`, iOS `.ipa`), the same web
  app packaged with Tauri 2 mobile.

There is no cloud service. The phone reaches the computer on the same Wi-Fi,
or from anywhere through Tailscale (its `100.x` address is in the QR code).
Everything after the handshake is end-to-end encrypted with a key that only
the computer and the paired phone know, so the network (or a future relay)
never sees terminal content.

## 1. Endpoints

The desktop listens on `0.0.0.0:<port>` (default **47420**, configurable)
only while remote control is enabled.

| Request | Answer |
|---|---|
| `GET /ws` with `Upgrade: websocket` | the protocol below |
| `GET /kilat.json` | `{"app":"kilat-code","proto":1}` (no secrets; lets a client check it reached Kilat) |
| `GET /` and any other path | the remote web app (static files, see §7) |

* At most 8 open WebSocket connections; the handshake must finish within 10 s.
* 5 failed handshakes from one IP within 60 s: that IP is refused for 60 s.
* Client frames larger than 1 MiB close the connection.

## 2. Pairing

The desktop UI "Connect a phone" creates a **pending device** with a random
id (16 hex chars) and a random 32-byte key, and shows a QR code of this URL:

```
http://<first host>:<port>/#pair=<base64url-no-padding(JSON)>
```

```json
{"v":1,"name":"<computer name>","hosts":["192.168.1.5","100.101.102.103"],"port":47420,"dev":"0123456789abcdef","key":"<base64url-no-padding 32 bytes>"}
```

* `hosts`: every non-loopback IPv4 address of the computer's interfaces that
  are up — private LAN ranges first (192.168/16, 10/8, 172.16/12), then
  Tailscale (100.64/10), then the rest.
* The fragment (`#…`) is never sent to the server in an HTTP request.
* The web app reads it from `location.hash`, stores the device and removes
  the hash (`history.replaceState`). The native app scans the same QR code
  (or the user pastes the URL).
* A pending device expires 10 minutes after it was created if nobody used it.
* On the first successful handshake of a pending device the device becomes
  `paired` (it no longer expires) and the desktop **rotates its key** (key
  rotation, §4): once the phone confirms the new key, the key in the QR
  code stops working, so a photo of the QR code is useless.

Device records live in `state.json` (`AppData.remote.devices`, no keys);
keys live in the OS keychain (service `kilat-code`, account
`remote-device:<id>`, and `remote-device:<id>:next` while a key rotation is
under way), cached in memory. Removing a device deletes both.

## 3. Handshake (plaintext JSON text frames)

`ns`, `nc`, `mac` are standard base64 **with** padding. `||` is byte
concatenation of: the ASCII label, the 32 raw bytes of `ns`, the 32 raw
bytes of `nc`. `K` is the device key (32 raw bytes; during a key rotation
the client uses whichever key it has saved, §4). HMAC = HMAC-SHA256.

1. server → `{"t":"hello","proto":1,"ns":"<32 random bytes>"}`
2. client → `{"t":"auth","dev":"<device id>","nc":"<32 random bytes>","mac":"<HMAC(K, "kilat/1 auth c" || ns || nc)>","name":"<phone name>","client":"android"|"ios"|"web"}`
3. server checks the device exists (paired, or pending and not expired) and
   the mac (constant-time compare) with the device key, or with its next key
   while a key rotation is under way (§4); the key that matches is `K` for
   steps 4 and 5. On failure:
   `{"t":"err","code":"unknown_device"|"bad_auth"|"expired"|"busy"}` then close.
4. server → `{"t":"ok","mac":"<HMAC(K, "kilat/1 auth s" || ns || nc)>"}`.
   The client verifies it (proves it talks to the computer it paired with)
   and closes on mismatch.
5. Session keys: `kc = HMAC(K, "kilat/1 c2s" || ns || nc)` (client → server),
   `ks = HMAC(K, "kilat/1 s2c" || ns || nc)` (server → client).

## 4. Encrypted frames

Every later frame is a **text** frame holding standard base64 (with padding)
of `ChaCha20-Poly1305(key, nonce, plaintext)` = ciphertext followed by the
16-byte tag, no AAD. The plaintext is one UTF-8 JSON message.

* nonce (12 bytes) = 4 zero bytes + the frame counter as u64 big-endian.
* Each direction has its own key and its own counter, starting at 0 and
  increasing by 1 per frame. A frame that does not decrypt closes the
  connection (this also rejects replayed or reordered frames).

### Key rotation

A device has its key `K` and, while a rotation is under way, a **next key**
`K'`. The desktop stores `K'` before the phone learns it and keeps `K`
working until the phone confirms it saved `K'`, so a connection lost in the
middle never locks the phone out.

1. First successful handshake of a pending device (with the QR code's key
   `K`): the desktop creates `K'` (32 random bytes), stores it, marks the
   device `paired` and sends it in `welcome` as `"rekey"`: **standard base64
   with padding** of the 32 bytes.
2. The client saves `K'` as its device key (persistently, replacing `K`),
   then sends `{"t":"rekeyed"}` (no `id`, no answer). The desktop makes `K'`
   the device key and deletes `K`.
3. Handshake with `K` while `K'` waits (the connection dropped before the
   client saved `K'`): accepted, and `welcome` carries the **same** `rekey`
   again; the client goes on with step 2.
4. Handshake with `K'` while it waits (the client saved `K'` but the
   connection dropped before `rekeyed`): accepted and counts as `rekeyed`;
   `welcome` has `"rekey": null`.

Once the rotation is done, `K` gets `bad_auth`. A `rekeyed` without a
`rekey` in this connection's `welcome` is ignored.

### Test vectors

```
K   = 00 01 02 … 1f   (32 bytes)   AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=
ns  = 20 21 22 … 3f                ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=
nc  = 40 41 42 … 5f                QEFCQ0RFRkdISUpLTE1OT1BRUlNUVVZXWFlaW1xdXl8=
auth c mac   et5iFEZ+YQ0R/wFXn8mHovmd+Fm5YXWC+dpyWb59Iss=
auth s mac   Va8+Brpc49izqQRfzWnUBaiSzSPgXJEyUEOketgudd0=
kc           wY4czcAYdvmS617tutOoY5qpSQNQkAOZsVS6ySkEkXY=
ks           +cHZwLVtlmwAoEgsvP32qzXQnwDz3ZzKC38zmiqqsDA=
c2s #0  {"t":"ping","id":1}               heuC+3c0hg0d5/J9byha/LszijQHBg1LcLUO1wy5gzFpT8c=
c2s #1  {"t":"ping","id":2}               E4c//0T3R0UwuVvqFOISSBQ/Ds7EAOE1tlASYxZKnPcXLWU=
s2c #0  {"t":"welcome","name":"laptop"}   H5k/KHPi+qW8FtPt/TRLH0h1izYQRS5WBRKJDmv/6bxORyssxwlPJAjs6zkcXS8=
pair URL for K above, dev 0123456789abcdef, name laptop, hosts 192.168.1.5 + 100.101.102.103, port 47420:
http://192.168.1.5:47420/#pair=eyJ2IjoxLCJuYW1lIjoibGFwdG9wIiwiaG9zdHMiOlsiMTkyLjE2OC4xLjUiLCIxMDAuMTAxLjEwMi4xMDMiXSwicG9ydCI6NDc0MjAsImRldiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJrZXkiOiJBQUVDQXdRRkJnY0lDUW9MREEwT0R4QVJFaE1VRlJZWEdCa2FHeHdkSGg4In0
```

## 5. Messages (inside encrypted frames)

Field names are camelCase. `th` is a thread id. Requests that want an answer
carry a numeric `id`; the server answers
`{"t":"res","id":n,"ok":true,"data":…}` or
`{"t":"res","id":n,"ok":false,"error":"<message in the desktop UI language>"}`.

### Server → client

| Message | When |
|---|---|
| `{"t":"welcome","name":"<computer>","version":"0.3.0","os":"windows"\|"macos"\|"linux","rekey":"<base64 32 bytes>"\|null}` | first encrypted frame. `rekey` (standard base64 with padding) is set during a key rotation: the client saves it as its device key right away, then sends `rekeyed` (§4). |
| `{"t":"state", …RemoteState}` | after `welcome`, and again whenever projects, threads (created / deleted / renamed / archived), accounts or settings change (debounced ~300 ms). Replaces everything the client knows. |
| `{"t":"thread","thread":ThreadMeta}` | a thread's meta changed (status, limit, title…). Insert it if unknown. |
| `{"t":"alert","threadId","kind":"done"\|"attention"\|"error"\|"limited","message"}` | same as the desktop's alerts |
| `{"t":"term","th","ev":TermEvent}` | output of the attached thread's terminal; `TermEvent` = `{"type":"reset"}` \| `{"type":"data","data":"…"}` \| `{"type":"exit","code":n\|null}` (exactly the desktop's `TermEvent`) |
| `{"t":"size","th","cols":n,"rows":n}` | the PTY size of the attached thread: right after each `term` reset (attach, or a new agent process), and whenever it changes for another reason than this connection's `resize` (the desktop view re-fits, another phone resizes, the size is put back after another phone left). Not sent to the connection whose `resize` caused it. See §6. |
| `{"t":"res",…}` | answer to a request |
| `{"t":"bye","reason":"revoked"\|"disabled"}` | sent before the server closes because the device was removed or remote control was turned off. The client deletes the device on `revoked`. |

`RemoteState`:

```ts
{
  projects: { id: string; name: string; path: string }[];
  threads: ThreadMeta[];               // same shape as src/lib/api.ts, archived included
  accounts: {                          // claude + codex accounts only
    id: string; provider: "claude" | "codex"; kind: string; label: string;
    email: string | null; plan: string | null; ready: boolean;
    limitedUntil: number | null; usage: AccountUsage | null;
  }[];
  claudeModels: string[];              // settings.claudeModels
  codexModels: { id: string; name: string }[];
}
```

### Client → server

| Message | Effect / answer `data` |
|---|---|
| `{"t":"attach","id","th"}` | show this thread on the phone. The server sends `term` reset + replay of the recent output, then live output. One attached thread per connection: attaching another detaches the previous. `data` = `{"live":bool,"cols":n,"rows":n}` (current terminal size, 0 when not running). |
| `{"t":"detach"}` | stop streaming |
| `{"t":"input","th","data"}` | type into the agent (`agent_write`). To send a prompt the client writes the text, waits ~300 ms, then writes `"\r"` (a single frame with text+`\r` is read as a paste with a newline). |
| `{"t":"resize","th","cols","rows"}` | resize the agent's terminal to the phone (see §6) |
| `{"t":"start","id","th","cols","rows"}` | start the agent (resumes its session) |
| `{"t":"stop","id","th"}` | stop the agent |
| `{"t":"switch","id","req":SwitchReq}` | continue with another account / provider (same `SwitchReq` as `agent_switch`) |
| `{"t":"wait","id","th","until":ms}` / `{"t":"waitCancel","id","th"}` / `{"t":"continue","id","th"}` / `{"t":"dismissLimit","id","th"}` | the limit choices, same as the desktop commands |
| `{"t":"newThread","id","projectId","provider","accountId","model","mode"}` | create a thread (same rules as `thread_create`, no worktree); `data` = `ThreadMeta`. The desktop UI shows it too. |
| `{"t":"ping","id"}` | `data` = `{}`. The client pings every 25 s and reconnects when no answer comes within 10 s. The server closes a connection that sent nothing for 75 s. |
| `{"t":"rekeyed"}` | the client saved the `rekey` of this connection's `welcome` (§4, key rotation). No `id`, no answer. |

Unknown message types are ignored (forward compatibility).

## 6. Terminal size

The agent has one terminal (one PTY), shared by the desktop view and the
phone. The phone fits its own size (about 40–60 columns): on `attach` and on
every rotation it sends `resize`. The server remembers the size from before
the phone's first `resize` and, when the phone detaches or disconnects while
the size is still the phone's, puts it back. The desktop emits
`agent-resized` `{threadId, cols, rows}` (Tauri event) after a remote resize;
the desktop view re-fits itself (sends its own size) when its window gets
focus or the user types in it. Last writer wins.

The server tells every connection showing the thread its PTY size with
`size` (§5): after the `term` reset of an attach or of a new agent process,
and whenever the size changes because of someone else (the desktop view
re-fitting, another phone, a size put back). The phone shows a "fit to
phone" action when the PTY size differs from its own; tapping it sends
`resize`.

## 7. Web app files

The remote web app is built by `vite build -c vite.remote.config.ts` into
`dist/remote/` (relative asset paths, `base: "./"`). Desktop release builds
embed `dist/` (Tauri assets), so the server answers `GET /x` with the asset
`remote/x` (`/` → `remote/index.html`) through the app's asset resolver;
debug builds read `<repo>/dist/remote/` from disk instead. `index.html` is
sent with `Cache-Control: no-store`; every response carries
`X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.

## 8. Security notes

* Remote control is off until the user turns it on; turning it off closes
  every connection.
* Anyone with a paired device can type into the agents (which can run
  commands), so pairing needs physical access to the unlocked computer
  (the QR code), the QR code's key is replaced on first use (it stops
  working once the phone confirms the new key, §4), and devices can be
  removed at any time (open connections of a removed device close
  immediately).
* The web app page itself comes over plain HTTP: an active attacker on the
  same network could tamper with it. The native app (code inside the app) and
  Tailscale (encrypted network) avoid that; the docs say so.
