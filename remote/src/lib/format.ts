// Times and limits, written like the desktop (src/lib/format.ts, src/lib/limits.ts;
// copied because those import the desktop's Tauri-bound i18n module).
import type { LimitInfo, RemoteAccount } from "./types";
import { t, locale } from "./i18n/index.svelte";

/** 90 s ago -> "1m" */
export function ago(ms: number, now = Date.now()): string {
  const s = (now - ms) / 1000;
  const a = t().fmt.ago;
  if (s < 60) return a.now;
  if (s < 3600) return `${Math.floor(s / 60)}${a.m}`;
  if (s < 86400) return `${Math.floor(s / 3600)}${a.h}`;
  return `${Math.floor(s / 86400)}${a.d}`;
}

/** When a limit resets: "15:30", "besok 09:00", "Sen 09:00", "9 Des 18:49". */
export function fmtReset(ms: number | null | undefined): string {
  if (!ms) return t().fmt.unknown;
  const d = new Date(ms);
  const now = new Date();
  const hm = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(d) - day(now)) / 86_400_000);
  if (diff <= 0) return hm;
  if (diff === 1) return `${t().fmt.tomorrow} ${hm}`;
  if (diff < 7) return `${t().fmt.days[d.getDay()]} ${hm}`;
  return `${d.toLocaleDateString(locale(), { day: "numeric", month: "short" })} ${hm}`;
}

/** 8_100_000 -> "2 jam 15 mnt" */
export function fmtIn(ms: number): string {
  const f = t().fmt;
  if (ms <= 60_000) return f.lessThanMinute;
  const m = Math.round(ms / 60_000);
  const d = Math.floor(m / 1440);
  const h = Math.floor((m % 1440) / 60);
  const mm = m % 60;
  if (d) return f.dh(d, h);
  if (h) return f.hm(h, mm);
  return f.m(mm);
}

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

function hour12(h: number, ap?: string): number {
  if (!ap) return h;
  const pm = ap.toLowerCase() === "pm";
  if (h === 12) return pm ? 12 : 0;
  return pm ? h + 12 : h;
}

function at(now: Date, h: number, m: number, month?: string, day?: number, year?: number): number | null {
  if (h > 23 || m > 59) return null;
  const d = new Date(now);
  d.setSeconds(0, 0);
  d.setHours(h, m);
  if (month && day) {
    const mi = MONTHS.indexOf(month.slice(0, 3).toLowerCase());
    if (mi < 0) return null;
    d.setMonth(mi, day);
    if (year) d.setFullYear(year);
    else if (d.getTime() < now.getTime() - 86_400_000) d.setFullYear(d.getFullYear() + 1);
    return d.getTime();
  }
  if (d.getTime() <= now.getTime()) d.setDate(d.getDate() + 1);
  return d.getTime();
}

/** Reset time written in a limit message (same rules as the desktop's parseReset). */
export function parseReset(message: string, now = new Date()): number | null {
  const rel = /(?:try again|resets?|reset)\s+in\s+((?:\d+\s*(?:days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)\b[\s,]*(?:and\s+)?)+)/i.exec(message);
  if (rel) {
    let ms = 0;
    for (const [, n, unit] of rel[1].matchAll(/(\d+)\s*([a-z]+)/gi)) {
      const u = unit.toLowerCase();
      const k = u.startsWith("d") ? 86_400_000 : u.startsWith("h") ? 3_600_000 : u.startsWith("m") ? 60_000 : 1000;
      ms += Number(n) * k;
    }
    if (ms > 0) return now.getTime() + ms;
  }
  const codex = /try again at\s+(?:([A-Za-z]{3,9})\s+(\d{1,2})(?:st|nd|rd|th)?,?\s*(\d{4})?\s+)?(\d{1,2}):(\d{2})\s*([AaPp][Mm])?/.exec(message);
  if (codex) {
    const [, mon, day, year, h, m, ap] = codex;
    return at(now, hour12(Number(h), ap), Number(m), mon, day ? Number(day) : undefined, year ? Number(year) : undefined);
  }
  const claude = /resets?\s+(?:at\s+)?(?:(?:on\s+)?([A-Za-z]{3,9})\s+(\d{1,2}),?\s+(?:at\s+)?)?(\d{1,2})(?::(\d{2}))?\s*([AaPp][Mm])/.exec(message);
  if (claude) {
    const [, mon, day, h, m, ap] = claude;
    return at(now, hour12(Number(h), ap), Number(m ?? 0), mon, day ? Number(day) : undefined);
  }
  return null;
}

/** Best guess of when a limited account can work again (null = unknown). */
export function resetFor(limit: LimitInfo, acc: RemoteAccount | undefined, now = Date.now()): number | null {
  if (limit.resetsAt && limit.resetsAt > now) return limit.resetsAt;
  const fromText = parseReset(limit.message, new Date(now));
  if (fromText && fromText > now) return fromText;
  const full = (acc?.usage?.windows ?? [])
    .filter((w) => w.usedPercent >= 90 && w.resetsAt && w.resetsAt > now)
    .sort((a, b) => b.usedPercent - a.usedPercent)[0];
  return full?.resetsAt ?? null;
}

export function providerLabel(p: string): string {
  return p === "codex" ? "ChatGPT" : "Claude";
}

/** "email · PLAN" */
export function accountIdentity(a: RemoteAccount | undefined): string {
  if (!a) return "";
  const parts = [a.email, a.plan?.toUpperCase()];
  if (a.kind === "apikey") parts.push("API key");
  return parts.filter(Boolean).join(" · ");
}

export function isLimited(a: RemoteAccount | undefined, now = Date.now()): boolean {
  return !!a?.limitedUntil && a.limitedUntil > now;
}
