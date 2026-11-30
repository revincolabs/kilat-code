// One socket interface, two transports: the browser WebSocket (the page is
// served by the computer itself) and the Tauri WebSocket plugin (the native
// app; the socket lives in Rust, so no mixed-content or cleartext rules
// apply). Text frames only.

export interface Sock {
  send(text: string): void;
  /** Closes without calling `onClose`. Safe to call twice. */
  close(): void;
}

export interface SockEvents {
  onText(text: string): void;
  /** The connection ended (not called after `close()`). */
  onClose(why: string): void;
}

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Opens a socket; rejects when it isn't open within `timeoutMs`. */
export function openSocket(url: string, ev: SockEvents, timeoutMs: number): Promise<Sock> {
  return isTauri ? openTauri(url, ev, timeoutMs) : openBrowser(url, ev, timeoutMs);
}

function openBrowser(url: string, ev: SockEvents, timeoutMs: number): Promise<Sock> {
  return new Promise((resolve, reject) => {
    let ws: WebSocket;
    try {
      ws = new WebSocket(url);
    } catch (e) {
      reject(e);
      return;
    }
    let open = false;
    let done = false;
    const timer = setTimeout(() => {
      if (open) return;
      done = true;
      ws.close();
      reject(new Error("timeout"));
    }, timeoutMs);
    const sock: Sock = {
      send: (text) => {
        if (ws.readyState === WebSocket.OPEN) ws.send(text);
      },
      close: () => {
        if (done) return;
        done = true;
        ws.close();
      },
    };
    ws.onopen = () => {
      open = true;
      clearTimeout(timer);
      resolve(sock);
    };
    ws.onmessage = (m) => {
      if (!done && typeof m.data === "string") ev.onText(m.data);
    };
    ws.onerror = () => {};
    ws.onclose = (c) => {
      clearTimeout(timer);
      if (!open) {
        if (!done) reject(new Error(`closed ${c.code}`));
        done = true;
        return;
      }
      if (done) return;
      done = true;
      ev.onClose(`closed ${c.code}${c.reason ? ` ${c.reason}` : ""}`);
    };
  });
}

type PluginMessage =
  | { type: "Text"; data: string }
  | { type: "Binary" | "Ping" | "Pong"; data: number[] }
  | { type: "Close"; data: { code: number; reason: string } | null };

async function openTauri(url: string, ev: SockEvents, timeoutMs: number): Promise<Sock> {
  const { Channel, invoke } = await import("@tauri-apps/api/core");
  let id: number | null = null;
  let done = false;
  // Frames can arrive before `connect` resolves: hold them until then.
  const early: PluginMessage[] = [];
  const handle = (m: PluginMessage) => {
    if (done) return;
    if (m.type === "Text") ev.onText(m.data);
    else if (m.type === "Close") {
      done = true;
      ev.onClose(m.data ? `closed ${m.data.code} ${m.data.reason}` : "closed");
    }
  };
  const channel = new Channel<PluginMessage>();
  channel.onmessage = (m) => (id === null ? early.push(m) : handle(m));

  // `send` is an async command: two in flight could reach the socket out of
  // order, and a frame out of order fails to decrypt (its counter). Chain them.
  let queue: Promise<unknown> = Promise.resolve();
  const sendRaw = (message: PluginMessage) => {
    if (id === null) return Promise.resolve();
    const sid = id;
    const p = queue.then(() => invoke("plugin:websocket|send", { id: sid, message }));
    queue = p.catch(() => {});
    return p;
  };
  const sock: Sock = {
    send: (text) => {
      if (done) return;
      sendRaw({ type: "Text", data: text }).catch((e) => {
        if (done) return;
        done = true;
        ev.onClose(`send failed: ${e}`);
      });
    },
    close: () => {
      if (done) return;
      done = true;
      sendRaw({ type: "Close", data: { code: 1000, reason: "" } }).catch(() => {});
    },
  };

  let timedOut = false;
  const connected = invoke<number>("plugin:websocket|connect", { url, onMessage: channel, config: {} });
  const timer = new Promise<never>((_, reject) =>
    setTimeout(() => {
      timedOut = true;
      reject(new Error("timeout"));
    }, timeoutMs),
  );
  // a connection that opens after we gave up is closed again
  connected.then((late) => {
    if (timedOut) invoke("plugin:websocket|send", { id: late, message: { type: "Close", data: null } }).catch(() => {});
  }, () => {});
  id = await Promise.race([connected, timer]);
  for (const m of early.splice(0)) handle(m);
  return sock;
}
