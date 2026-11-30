// Kilat Remote on the desktop side: the server's live status, the QR code
// being shown, and the device actions. The server itself is in
// src-tauri/src/remote/ (protocol: remote/PROTOCOL.md).
import { listen } from "@tauri-apps/api/event";
import { api, type PairInfo, type RemoteDevice, type RemoteStatus } from "./api";
import { fail, toast } from "./state.svelte";
import { t } from "./i18n/index.svelte";

export const DEFAULT_PORT = 47420;

export const remote = $state({
  /** null until the first `remote_status` answer */
  status: null as RemoteStatus | null,
  /** the QR code on screen, until it's dismissed (it may have expired or been used meanwhile) */
  pair: null as PairInfo | null,
  busy: false,
});

/** Answers can arrive out of order; only the newest one is applied. */
let seq = 0;
/** when each phone was last announced, so a flaky connection doesn't repeat the toast */
const announced: Record<string, number> = {};
const ANNOUNCE_GAP = 2 * 60_000;

function apply(s: RemoteStatus) {
  const before = remote.status;
  if (before) {
    for (const d of s.devices) {
      const was = before.devices.find((x) => x.id === d.id);
      if (!d.connected || was?.connected) continue;
      if (Date.now() - (announced[d.id] ?? 0) > ANNOUNCE_GAP) toast(t().remote.connectedToast(deviceName(d)), "ok");
      announced[d.id] = Date.now();
    }
  }
  remote.status = s;
}

export async function refreshRemote() {
  const n = ++seq;
  try {
    const s = await api.remoteStatus();
    if (n === seq) apply(s);
  } catch {}
}

export async function initRemote() {
  await listen("remote-changed", () => refreshRemote());
  await refreshRemote();
}

export async function setRemote(enabled: boolean, port: number) {
  remote.busy = true;
  try {
    seq++;
    apply(await api.remoteSet(enabled, port));
  } catch (e) {
    fail(e);
  } finally {
    remote.busy = false;
  }
}

/** Show a new single-use QR code (turns remote control on if needed). */
export async function pairPhone() {
  remote.busy = true;
  try {
    const info = await api.remotePair();
    await refreshRemote();
    remote.pair = info;
  } catch (e) {
    fail(e);
  } finally {
    remote.busy = false;
  }
}

/** Hide the QR code; a device that hasn't paired yet is removed so the code stops working. */
export async function closePair() {
  const p = remote.pair;
  remote.pair = null;
  const d = p && remote.status?.devices.find((x) => x.id === p.deviceId);
  if (d && !d.paired) await revokeDevice(d.id);
}

export async function revokeDevice(id: string) {
  try {
    seq++;
    apply(await api.remoteRevoke(id));
    return true;
  } catch (e) {
    fail(e);
    return false;
  }
}

export async function renameDevice(id: string, name: string) {
  try {
    seq++;
    apply(await api.remoteRename(id, name));
    return true;
  } catch (e) {
    fail(e);
    return false;
  }
}

export function deviceName(d: RemoteDevice): string {
  return d.name.trim() || t().remote.unnamed;
}

export function connectedCount(): number {
  return remote.status?.devices.filter((d) => d.connected).length ?? 0;
}

/** 100.64.0.0/10: Tailscale (CGNAT) addresses. */
export function isTailscale(host: string): boolean {
  const [a, b] = host.split(".").map(Number);
  return a === 100 && b >= 64 && b <= 127;
}
