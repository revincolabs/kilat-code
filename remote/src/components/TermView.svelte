<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { Terminal } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import "@xterm/xterm/css/xterm.css";
  import Icon from "./Icon.svelte";
  import { app, errText, fail, note, onTerm, request, session, type TermFeed } from "../lib/store.svelte";
  import { autoStart } from "../lib/autostart";
  import { providerLabel } from "../lib/format";
  import { t } from "../lib/i18n/index.svelte";
  import type { AttachInfo, ThreadMeta } from "../lib/types";

  /**
   * The agent's terminal on the computer, mirrored. Read-mostly: typing goes
   * through the input row and the key bar of the thread screen, which call
   * the functions exported here.
   *
   * Size (PROTOCOL §6): the phone fits its own size and sends `resize` on
   * attach. When someone else resizes the PTY (`size`: the desktop view, another
   * phone), the xterm takes the PTY's size so lines don't wrap into garbage,
   * scaled down to the screen width (and panned sideways when still wider),
   * and a "Fit to phone" chip takes the size back. Typing from the phone takes
   * it back too, like the desktop view does when its user types.
   */
  let { dev, thread, running = $bindable(false) }: { dev: string; thread: ThreadMeta; running?: boolean } = $props();

  const th = untrack(() => thread.id);
  let el: HTMLDivElement;
  let term: Terminal | null = null;
  let fit: FitAddon;
  let ready = $state(false);
  /** the agent has a terminal (PTY) on the computer */
  let live = $state(false);
  let attached = $state(false);
  let starting = $state(false);
  let scrolledUp = $state(false);
  /** the PTY has someone else's size */
  let foreign = $state(false);
  let pty = $state({ cols: 0, rows: 0 });
  let fitDims: { cols: number; rows: number } | null = null;
  let panX = 0;
  let lastSize = "";
  let attachGen = 0;
  let buffering = false;
  let buffer: TermFeed[] = [];

  const online = $derived(session(dev)?.conn.status === "online");
  $effect(() => {
    running = live;
  });

  // (re)attach whenever the connection is up: after a reconnect the computer replays the screen
  $effect(() => {
    if (ready && online) untrack(attach);
    else attached = false;
  });

  $effect(() => {
    const size = app.fontSize;
    untrack(() => {
      if (!term || term.options.fontSize === size) return;
      term.options.fontSize = size;
      refit();
      requestAnimationFrame(layout);
    });
  });

  function apply(ev: TermFeed) {
    if (!term) return;
    if (ev.type === "reset") {
      term.reset();
      live = true;
    } else if (ev.type === "data") {
      term.write(ev.data);
    } else if (ev.type === "size") {
      onSize(ev.cols, ev.rows);
    } else {
      const code = ev.code != null ? t().thread.exitCode(ev.code) : "";
      term.write(`\r\n\x1b[90m${t().thread.stopped(code)}\x1b[0m\r\n`);
      live = false;
      foreign = false;
      refit();
    }
  }

  async function attach() {
    const gen = ++attachGen;
    buffering = true;
    buffer = [];
    try {
      const info = await request<AttachInfo>(dev, { t: "attach", th });
      if (gen !== attachGen || !term) return;
      const replay = buffer.splice(0);
      buffering = false;
      attached = true;
      live = !!info?.live;
      // the replay was drawn at the PTY's size: render it at that size, then fit to the phone
      if (live && info.cols > 0 && info.rows > 0) {
        pty = { cols: info.cols, rows: info.rows };
        term.resize(info.cols, info.rows);
      }
      for (const ev of replay) apply(ev);
      live = !!info?.live;
      foreign = false;
      term.write("", () => {
        if (gen === attachGen) refit(true);
      });
      if (!live && autoStart.delete(th)) start();
    } catch (e) {
      if (gen !== attachGen) return;
      buffering = false;
      for (const ev of buffer.splice(0)) apply(ev);
      if (online) term?.write(`\r\n\x1b[31m${errText(e)}\x1b[0m\r\n`);
    }
  }

  function visible(): boolean {
    return !!term && !!el && el.offsetParent !== null && el.clientWidth >= 40 && el.clientHeight >= 40;
  }

  /** Fit to the phone; tell the computer when the size changed. With someone else's size: only re-scale. */
  function refit(force = false) {
    if (!term || !visible()) return;
    const dims = fit.proposeDimensions();
    if (!dims || !dims.cols || !dims.rows || !isFinite(dims.cols)) return;
    fitDims = { cols: dims.cols, rows: dims.rows };
    if (foreign && !(pty.cols === dims.cols && pty.rows === dims.rows)) {
      layout();
      return;
    }
    foreign = false;
    if (term.cols !== dims.cols || term.rows !== dims.rows) term.resize(dims.cols, dims.rows);
    layout();
    const size = `${dims.cols}x${dims.rows}`;
    if (live && attached && (force || size !== lastSize)) {
      if (note(dev, { t: "resize", th, cols: dims.cols, rows: dims.rows })) {
        lastSize = size;
        pty = { cols: dims.cols, rows: dims.rows };
      }
    }
  }

  /** The PTY was resized by someone else. */
  function onSize(cols: number, rows: number) {
    if (!term) return;
    pty = { cols, rows };
    lastSize = `${cols}x${rows}`;
    if (fitDims && fitDims.cols === cols && fitDims.rows === rows) {
      foreign = false;
      if (term.cols !== cols || term.rows !== rows) term.resize(cols, rows);
      layout();
      return;
    }
    foreign = true;
    panX = 0;
    term.resize(cols, rows);
    layout();
    requestAnimationFrame(layout);
  }

  /** "Fit to phone": take the PTY's size back. */
  export function fitToPhone() {
    foreign = false;
    panX = 0;
    refit(true);
  }

  /** Scale (and pan) the terminal while it has someone else's size. */
  function layout() {
    const xt = term?.element;
    if (!xt) return;
    if (!foreign) {
      xt.style.width = xt.style.height = xt.style.transform = "";
      return;
    }
    const screen = xt.querySelector(".xterm-screen") as HTMLElement | null;
    if (!screen) return;
    const sw = screen.offsetWidth;
    const sh = screen.offsetHeight;
    const W = el.clientWidth;
    const H = el.clientHeight;
    if (!sw || !sh) return;
    const s = Math.max(0.5, Math.min(1, W / sw));
    panX = Math.max(0, Math.min(panX, sw * s - W));
    // taller than the screen: keep the bottom (the prompt) in view
    const ty = Math.min(0, H - sh * s);
    xt.style.width = `${sw}px`;
    xt.style.height = `${sh}px`;
    xt.style.transformOrigin = "0 0";
    xt.style.transform = `translate(${-panX}px, ${ty}px) scale(${s})`;
  }

  export async function start() {
    if (starting || !term) return;
    starting = true;
    try {
      foreign = false;
      refit();
      // the view may close while the agent starts (term is null then)
      const { cols, rows } = term;
      await request(dev, { t: "start", th, cols, rows }, 30_000);
      live = true;
      lastSize = `${cols}x${rows}`;
      pty = { cols, rows };
    } catch (e) {
      fail(e);
    } finally {
      starting = false;
    }
  }

  export async function stop() {
    try {
      await request(dev, { t: "stop", th });
    } catch (e) {
      fail(e);
    }
  }

  function write(data: string): boolean {
    if (foreign) fitToPhone();
    const ok = note(dev, { t: "input", th, data });
    if (ok) term?.scrollToBottom();
    return ok;
  }

  /** What the desktop's Shift+Enter writes: a new line inside the agent's prompt. */
  function newlineSeq(): string {
    return thread.provider === "codex" ? "\n" : "\x1b\r";
  }

  /**
   * Types a prompt: the text, ~300 ms later Enter (one frame with text + "\r"
   * would read as a paste with a new line). Several lines go in as one paste.
   */
  export function sendText(text: string): boolean {
    let data = text.replace(/\r\n?/g, "\n");
    if (data.includes("\n")) {
      data = term?.modes.bracketedPasteMode ? `\x1b[200~${data.replace(/\n/g, "\r")}\x1b[201~` : data.replace(/\n/g, newlineSeq());
    }
    if (!write(data)) return false;
    setTimeout(() => write("\r"), 300);
    return true;
  }

  const ARROWS: Record<string, string> = { up: "A", down: "B", right: "C", left: "D" };

  /** A key from the key bar. */
  export function key(k: string): boolean {
    if (k in ARROWS) return write((term?.modes.applicationCursorKeysMode ? "\x1bO" : "\x1b[") + ARROWS[k]);
    if (k === "newline") return write(newlineSeq());
    return write(k);
  }

  function toBottom() {
    term?.scrollToBottom();
    scrolledUp = false;
  }

  /** Our own touch scrolling through the scrollback (with momentum); sideways it pans a wide terminal. */
  function touchScroll(node: HTMLElement) {
    let lastX = 0;
    let lastY = 0;
    let lastT = 0;
    let vel = 0;
    let acc = 0;
    let raf = 0;
    let axis: "x" | "y" | null = null;
    let startX = 0;
    let startY = 0;
    const lineH = () => {
      const screen = node.querySelector(".xterm-screen") as HTMLElement | null;
      return term && screen ? screen.clientHeight / term.rows : 16;
    };
    const scrollBy = (px: number) => {
      if (!term) return;
      acc += px;
      const h = lineH();
      const n = Math.trunc(acc / h);
      if (n) {
        term.scrollLines(n);
        acc -= n * h;
      }
    };
    const begin = (e: TouchEvent) => {
      cancelAnimationFrame(raf);
      startX = lastX = e.touches[0].clientX;
      startY = lastY = e.touches[0].clientY;
      lastT = performance.now();
      vel = 0;
      acc = 0;
      axis = null;
    };
    const move = (e: TouchEvent) => {
      const x = e.touches[0].clientX;
      const y = e.touches[0].clientY;
      const tNow = performance.now();
      if (!axis && Math.hypot(x - startX, y - startY) > 6) axis = foreign && Math.abs(x - startX) > Math.abs(y - startY) ? "x" : "y";
      if (axis === "x") {
        panX += lastX - x;
        layout();
      } else if (axis === "y") {
        const dy = lastY - y;
        vel = dy / Math.max(1, tNow - lastT);
        scrollBy(dy);
      }
      lastX = x;
      lastY = y;
      lastT = tNow;
      e.preventDefault();
      e.stopPropagation();
    };
    const end = () => {
      if (axis !== "y") return;
      let v = vel * 16;
      if (performance.now() - lastT > 80) v = 0;
      const step = () => {
        if (Math.abs(v) < 0.6) return;
        scrollBy(v);
        v *= 0.94;
        raf = requestAnimationFrame(step);
      };
      raf = requestAnimationFrame(step);
    };
    node.addEventListener("touchstart", begin, { passive: true, capture: true });
    node.addEventListener("touchmove", move, { passive: false, capture: true });
    node.addEventListener("touchend", end, { passive: true, capture: true });
    return () => {
      cancelAnimationFrame(raf);
      node.removeEventListener("touchstart", begin, { capture: true });
      node.removeEventListener("touchmove", move, { capture: true });
      node.removeEventListener("touchend", end, { capture: true });
    };
  }

  onMount(() => {
    let disposed = false;
    const off = onTerm(dev, th, (ev) => {
      if (buffering) buffer.push(ev);
      else apply(ev);
    });
    const untouch = touchScroll(el);
    let ro: ResizeObserver | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;

    (async () => {
      // xterm measures the font when it opens: load the bundled mono first
      try {
        await document.fonts.load(`${app.fontSize}px "JetBrains Mono Variable"`);
      } catch {}
      if (disposed) return;
      term = new Terminal({
        fontFamily: '"JetBrains Mono Variable", "SF Mono", Menlo, "Cascadia Mono", Consolas, monospace',
        fontSize: app.fontSize,
        lineHeight: 1.1,
        cursorBlink: false,
        disableStdin: true,
        scrollback: 5000,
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
      // tapping the terminal must not open the on-screen keyboard
      const ta = term.textarea;
      if (ta) {
        ta.readOnly = true;
        ta.inputMode = "none";
        ta.tabIndex = -1;
      }
      const sync = () => {
        const b = term!.buffer.active;
        scrolledUp = b.viewportY < b.baseY;
      };
      term.onScroll(sync);
      term.onWriteParsed(sync);
      refit();
      ro = new ResizeObserver(() => {
        clearTimeout(timer);
        timer = setTimeout(() => refit(), 120);
      });
      ro.observe(el);
      ready = true;
    })();

    return () => {
      disposed = true;
      attachGen++;
      off();
      untouch();
      ro?.disconnect();
      clearTimeout(timer);
      if (attached) note(dev, { t: "detach" });
      term?.dispose();
      term = null;
    };
  });
</script>

<div class="wrap">
  <div class="term" bind:this={el}></div>
  {#if foreign && attached && live}
    <button class="fit small" onclick={fitToPhone}>
      <Icon name="refresh" size={15} />{t().thread.fitToPhone}<span class="mono dims">{pty.cols}×{pty.rows}</span>
    </button>
  {/if}
  {#if scrolledUp}
    <button class="tobottom" aria-label={t().thread.toBottom} onclick={toBottom}><Icon name="chevronDown" size={20} /></button>
  {/if}
  {#if attached && !live && !thread.limit && !thread.waitUntil}
    <div class="ended">
      <div class="txt">
        <b>{t().thread.agentOff(providerLabel(thread.provider))}</b>
        <span>{t().thread.resumes}</span>
      </div>
      <button class="primary" disabled={starting || !online} onclick={start}>
        {#if starting}<span class="spin"></span>{t().thread.starting}{:else}<Icon name="play" size={15} />{t().thread.run}{/if}
      </button>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
    height: 100%;
    background: var(--bg);
  }
  .term {
    position: absolute;
    inset: 6px calc(4px + var(--safe-r)) 2px calc(8px + var(--safe-l));
    overflow: hidden;
    touch-action: none;
  }
  .term :global(.xterm) {
    height: 100%;
  }
  .term :global(.xterm-viewport) {
    background: transparent !important;
  }
  .fit {
    position: absolute;
    top: 10px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 2;
    gap: 8px;
    background: var(--bg-3);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  }
  .fit :global(svg) {
    color: var(--accent);
  }
  .dims {
    font-size: 11.5px;
    color: var(--muted);
  }
  .tobottom {
    position: absolute;
    right: calc(12px + var(--safe-r));
    bottom: 12px;
    width: 42px;
    min-width: 42px;
    min-height: 42px;
    padding: 0;
    border-radius: 50%;
    background: var(--bg-3);
    color: var(--fg);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  }
  .ended {
    position: absolute;
    left: calc(12px + var(--safe-l));
    right: calc(12px + var(--safe-r));
    bottom: 12px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 10px 10px 14px;
    background: var(--bg-2);
    border-radius: var(--radius);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  }
  .txt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 14px;
  }
  .txt span {
    font-size: 12.5px;
    color: var(--muted);
  }
  .ended button {
    flex: none;
    min-height: 44px;
  }
</style>
