<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { Terminal } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import { api, errMsg, type TermEvent, type ThreadMeta } from "../lib/api";
  import { app, providerLabel } from "../lib/state.svelte";
  import { isMac } from "../lib/platform";
  import Icon from "./Icon.svelte";
  import { t as tr } from "../lib/i18n/index.svelte";

  /**
   * The real `claude` / `codex` terminal UI of one thread. The process lives
   * in the backend: this view only attaches to it, so hiding or closing the
   * view never stops the agent.
   */
  let { thread, active }: { thread: ThreadMeta; active: boolean } = $props();

  // A view belongs to one thread for its whole life (keyed by id).
  const tid = untrack(() => thread.id);
  let el: HTMLDivElement;
  let term: Terminal;
  let fit: FitAddon;
  let viewId: number | null = null;
  let starting = $state(false);
  const ended = $derived(!!app.exited[tid]);
  /**
   * A phone (Kilat Remote) resized the shared terminal to its own size, so the
   * agent draws for the phone. The view takes its size back on window focus,
   * on the next keystroke, or when the user clicks the notice.
   */
  let stale = $state(false);

  function doFit() {
    if (!el || el.offsetParent === null) return; // hidden
    try {
      fit.fit();
      api.agentResize(tid, term.cols, term.rows).catch(() => {});
      stale = false;
    } catch {}
  }

  function refitIfStale() {
    if (stale) doFit();
  }

  function onEvent(ev: TermEvent) {
    if (ev.type === "reset") {
      term.reset();
      app.exited[tid] = false;
    } else if (ev.type === "data") {
      term.write(ev.data);
    } else {
      term.write(`\r\n\x1b[90m[agent berhenti${ev.code != null ? `, kode ${ev.code}` : ""}]\x1b[0m\r\n`);
      app.exited[tid] = true;
    }
  }

  async function start() {
    if (starting) return;
    starting = true;
    try {
      doFit();
      await api.agentStart(tid, term.cols, term.rows);
    } catch (e) {
      term.write(`\r\n\x1b[31m${errMsg(e)}\x1b[0m\r\n`);
      app.exited[tid] = true;
    } finally {
      starting = false;
    }
  }

  onMount(() => {
    term = new Terminal({
      fontFamily: "'Cascadia Code', 'Cascadia Mono', Consolas, 'SF Mono', Menlo, 'DejaVu Sans Mono', 'Ubuntu Mono', monospace",
      fontSize: app.data.settings.fontSize || 13,
      cursorBlink: true,
      scrollback: 10000,
      allowProposedApi: false,
      theme: {
        background: "#0f0f0e",
        foreground: "#ecebe5",
        cursor: "#ffc83d",
        cursorAccent: "#0f0f0e",
        selectionBackground: "#4a4128",
        black: "#1d1d1b",
        brightBlack: "#6b6a63",
      },
    });
    fit = new FitAddon();
    term.loadAddon(fit);
    term.open(el);
    term.attachCustomKeyEventHandler((e) => {
      if (e.type !== "keydown") return true;
      const k = e.key.toLowerCase();
      // macOS: every Cmd shortcut (copy, paste, Kilat's own) is the app's;
      // Ctrl keeps its terminal meaning (Ctrl+C interrupts the agent).
      if (isMac && e.metaKey) return false;
      if (!isMac) {
        // Paste / copy go through the browser.
        if (e.ctrlKey && !e.shiftKey && k === "v") return false;
        if (e.ctrlKey && k === "c" && term.hasSelection()) return false;
        if (e.ctrlKey && e.shiftKey && k === "c") return false;
        // Kilat shortcuts.
        if (e.ctrlKey && !e.shiftKey && !e.altKey && (k === "`" || k === "p")) return false;
      }
      // Shift+Enter: new line in the prompt (both CLIs read Enter alone as "send").
      if (e.key === "Enter" && e.shiftKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        refitIfStale();
        api.agentWrite(tid, thread.provider === "codex" ? "\n" : "\x1b\r").catch(() => {});
        return false;
      }
      return true;
    });
    const sub = term.onData((d) => {
      api.agentWrite(tid, d).catch(() => {});
    });
    // Only a real keystroke takes the size back from a phone: onData also
    // carries the terminal's own reports (focus in/out, cursor position…).
    const keys = term.onKey(() => refitIfStale());
    // PROTOCOL.md §6: last writer wins; the phone tells us when it resized.
    const unlisten = listen<{ threadId: string; cols: number; rows: number }>("agent-resized", (e) => {
      if (e.payload.threadId !== tid || !term) return;
      stale = e.payload.cols !== term.cols || e.payload.rows !== term.rows;
    });
    window.addEventListener("focus", refitIfStale);
    requestAnimationFrame(async () => {
      doFit();
      try {
        const r = await api.agentAttach(tid, onEvent);
        viewId = r.viewId;
        if (!r.live && !app.exited[tid]) await start();
        else doFit();
      } catch (e) {
        term.write(`\x1b[31m${errMsg(e)}\x1b[0m\r\n`);
      }
    });
    // While a phone has the size, a layout change here (a banner, the window)
    // only re-fits this view; the size goes back on focus or a keystroke.
    const ro = new ResizeObserver(() => {
      if (!stale) return doFit();
      try {
        if (el.offsetParent !== null) fit.fit();
      } catch {}
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      sub.dispose();
      keys.dispose();
      unlisten.then((f) => f()).catch(() => {});
      window.removeEventListener("focus", refitIfStale);
      if (viewId != null) api.agentDetach(tid, viewId).catch(() => {});
      term.dispose();
    };
  });

  $effect(() => {
    if (active)
      requestAnimationFrame(() => {
        doFit();
        term?.focus();
      });
  });
</script>

<div class="wrap">
  <div class="term" bind:this={el}></div>
  {#if stale}
    <button
      class="phone-size"
      onclick={() => {
        doFit();
        term?.focus();
      }}><Icon name="phone" size={12} />{tr().terminal.phoneSized}</button
    >
  {/if}
  {#if ended}
    <div class="ended">
      <span class="dot"></span>
      <span>{tr().terminal.agentOff(providerLabel(thread.provider))} <span class="muted">{tr().terminal.resumes}</span></span>
      <button class="primary" disabled={starting} onclick={start}><Icon name="play" size={12} />{starting ? tr().terminal.starting : tr().terminal.runAgain}</button>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
    height: 100%;
  }
  .term {
    width: 100%;
    height: 100%;
    padding: 8px 0 0 12px;
  }
  .term :global(.xterm) {
    height: 100%;
  }
  .term :global(.xterm-viewport) {
    background: transparent !important;
  }
  .phone-size {
    position: absolute;
    top: 8px;
    right: 16px;
    min-height: 24px;
    padding: 0 10px;
    gap: 6px;
    background: var(--bg-2);
    color: var(--fg-2);
    font-size: 11.5px;
  }
  .phone-size:hover:not(:disabled) {
    color: var(--fg);
  }
  .ended {
    position: absolute;
    left: 50%;
    bottom: 18px;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 6px 6px 12px;
    background: var(--bg-2);
    border: 1px solid var(--line-2);
    border-radius: var(--radius);
    box-shadow: var(--shadow-pop);
    font-size: 12.5px;
    white-space: nowrap;
  }
</style>
