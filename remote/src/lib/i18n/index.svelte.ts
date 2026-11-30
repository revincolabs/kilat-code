// UI language: Indonesian when the phone's language is Indonesian, English otherwise.
import { id, type Dict } from "./id";
import { en } from "./en";

export type Lang = "id" | "en";

const dicts: Record<Lang, Dict> = { id, en };

function phoneLang(): Lang {
  return (navigator.language || "").toLowerCase().startsWith("id") ? "id" : "en";
}

export const i18n = $state<{ lang: Lang }>({ lang: phoneLang() });

export function initLang() {
  i18n.lang = phoneLang();
  document.documentElement.lang = i18n.lang;
}

/** The text of the current language. Reading it inside markup keeps it reactive. */
export function t(): Dict {
  return dicts[i18n.lang];
}

/** BCP-47 locale for dates and times. */
export function locale(): string {
  return i18n.lang === "id" ? "id-ID" : "en-US";
}
