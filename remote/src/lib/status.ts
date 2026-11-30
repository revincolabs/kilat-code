// Thread status markers, same meaning and colours as the desktop sidebar
// (src/components/Sidebar.svelte): working = yellow pulse, needs permission /
// limit hit / waiting = orange, ready = green, not running = grey.
import type { ThreadMeta } from "./types";

export type StatusKey = "running" | "attention" | "waiting" | "limited" | "ready" | "off";

export function statusKey(t: ThreadMeta): StatusKey {
  if (t.status === "running") return "running";
  if (t.status === "attention") return "attention";
  if (t.status === "limited") return t.waitUntil ? "waiting" : "limited";
  if (t.status === "ready") return "ready";
  return "off";
}

/** class for `.dot` */
export function dotClass(k: StatusKey): string {
  if (k === "running") return "run";
  if (k === "ready") return "ok";
  if (k === "off") return "";
  return "warn";
}
