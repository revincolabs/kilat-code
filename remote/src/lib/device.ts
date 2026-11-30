// What this phone calls itself in the handshake ("Android · Chrome",
// "iPhone · Safari", "Android · Kilat Remote") and which client it is.
import { isTauri } from "./transport.ts";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const touchMac = /Macintosh/.test(ua) && typeof navigator !== "undefined" && navigator.maxTouchPoints > 1;

export const isIOS = /iPhone|iPad|iPod/.test(ua) || touchMac;
export const isAndroid = /Android/.test(ua);

function device(): string {
  if (/iPad/.test(ua) || touchMac) return "iPad";
  if (/iPhone|iPod/.test(ua)) return "iPhone";
  if (isAndroid) return /Mobile/.test(ua) ? "Android" : "Android tablet";
  if (/Windows/.test(ua)) return "Windows";
  if (/Mac OS X|Macintosh/.test(ua)) return "Mac";
  if (/CrOS/.test(ua)) return "ChromeOS";
  if (/Linux/.test(ua)) return "Linux";
  return "Phone";
}

function browser(): string {
  if (/EdgA|EdgiOS|Edg\//.test(ua)) return "Edge";
  if (/SamsungBrowser/.test(ua)) return "Samsung Internet";
  if (/OPR\/|OPT\//.test(ua)) return "Opera";
  if (/Firefox|FxiOS/.test(ua)) return "Firefox";
  if (/CriOS|Chrome\//.test(ua)) return "Chrome";
  if (/Safari/.test(ua)) return "Safari";
  return "Browser";
}

export const deviceName = `${device()} · ${isTauri ? "Kilat Remote" : browser()}`;

export const clientKind: "android" | "ios" | "web" = !isTauri ? "web" : isIOS ? "ios" : "android";

/** a phone or tablet (touch first), not a computer's browser */
export const isMobile = isIOS || isAndroid;
