// Message shapes of PROTOCOL §5. ThreadMeta, SwitchReq and TermEvent are the
// desktop's own types (type-only import: nothing from Tauri is bundled).
import type {
  AccountUsage,
  LimitInfo,
  Mode,
  Provider,
  Status,
  SwitchReq,
  TermEvent,
  ThreadMeta,
} from "../../../src/lib/api";

export type { AccountUsage, LimitInfo, Mode, Provider, Status, SwitchReq, TermEvent, ThreadMeta };

export interface RemoteProject {
  id: string;
  name: string;
  path: string;
}

export interface RemoteAccount {
  id: string;
  provider: Provider;
  kind: string;
  label: string;
  email: string | null;
  plan: string | null;
  ready: boolean;
  limitedUntil: number | null;
  usage: AccountUsage | null;
}

export interface RemoteState {
  projects: RemoteProject[];
  threads: ThreadMeta[];
  accounts: RemoteAccount[];
  claudeModels: string[];
  codexModels: { id: string; name: string }[];
}

export interface Welcome {
  name: string;
  version: string;
  os: "windows" | "macos" | "linux" | string;
  rekey: string | null;
}

export type AlertKind = "done" | "attention" | "error" | "limited";

export type ServerMsg =
  | ({ t: "welcome" } & Welcome)
  | ({ t: "state" } & RemoteState)
  | { t: "thread"; thread: ThreadMeta }
  | { t: "alert"; threadId: string; kind: AlertKind; message: string }
  | { t: "term"; th: string; ev: TermEvent }
  /** the attached thread's PTY was resized by someone else (the desktop view, another phone) */
  | { t: "size"; th: string; cols: number; rows: number }
  | { t: "res"; id: number; ok: boolean; data?: unknown; error?: string }
  | { t: "bye"; reason: "revoked" | "disabled" | string };

/** Requests without `id` (the connection adds it). */
export type ClientReq =
  | { t: "attach"; th: string }
  | { t: "start"; th: string; cols: number; rows: number }
  | { t: "stop"; th: string }
  | { t: "switch"; req: SwitchReq }
  | { t: "wait"; th: string; until: number }
  | { t: "waitCancel"; th: string }
  | { t: "continue"; th: string }
  | { t: "dismissLimit"; th: string }
  | { t: "newThread"; projectId: string; provider: Provider; accountId: string; model: string; mode: Mode }
  | { t: "ping" };

/** Messages without an answer. */
export type ClientNote =
  /** the key from `welcome.rekey` is stored for good: the computer can drop the old one */
  | { t: "rekeyed" }
  | { t: "detach" }
  | { t: "input"; th: string; data: string }
  | { t: "resize"; th: string; cols: number; rows: number };

export interface AttachInfo {
  live: boolean;
  cols: number;
  rows: number;
}
