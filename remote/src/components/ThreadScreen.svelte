<script lang="ts">
  import { untrack } from "svelte";
  import Header from "./Header.svelte";
  import Icon from "./Icon.svelte";
  import ConnBanner from "./ConnBanner.svelte";
  import TermView from "./TermView.svelte";
  import KeyBar from "./KeyBar.svelte";
  import Sheet from "./Sheet.svelte";
  import LimitSheet from "./LimitSheet.svelte";
  import SwitchSheet from "./SwitchSheet.svelte";
  import { app, back, closeSheet, fail, openSheet, request, session, setFontSize, thread as findThread } from "../lib/store.svelte";
  import { fmtIn, fmtReset, providerLabel } from "../lib/format";
  import { dotClass, statusKey } from "../lib/status";
  import { isMobile } from "../lib/device";
  import { twoTap } from "../lib/twotap.svelte";
  import { t } from "../lib/i18n/index.svelte";

  let { dev, th }: { dev: string; th: string } = $props();

  const s = $derived(session(dev));
  const thread = $derived(findThread(dev, th));
  const online = $derived(s?.conn.status === "online");
  const acc = $derived(s?.state?.accounts.find((a) => a.id === thread?.accountId));
  const key = $derived(thread ? statusKey(thread) : "off");

  let tv = $state<ReturnType<typeof TermView>>();
  let running = $state(false);
  let text = $state("");
  let ta = $state<HTMLTextAreaElement>();

  // a new limit opens its choices once; closing them leaves a banner
  let shownLimit = 0;
  $effect(() => {
    const l = thread?.limit;
    if (l && !thread?.waitUntil && l.at !== shownLimit) {
      shownLimit = l.at;
      untrack(() => {
        if (!app.sheet) openSheet("limit");
      });
    }
  });
  $effect(() => {
    // the limit went away (switched, dismissed, waiting): its sheet too
    if (app.sheet === "limit" && (!thread?.limit || thread.waitUntil)) untrack(closeSheet);
  });

  function grow() {
    if (!ta) return;
    ta.style.height = "auto";
    ta.style.height = `${Math.min(ta.scrollHeight, 148)}px`;
    ta.style.overflowY = ta.scrollHeight > 148 ? "auto" : "hidden";
  }

  function send() {
    if (!text.trim() || !tv) return;
    if (!tv.sendText(text)) return fail(new Error("offline"));
    text = "";
    requestAnimationFrame(grow);
  }

  function onkey(k: string) {
    if (!tv?.key(k)) fail(new Error("offline"));
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.isComposing) return;
    // phones: Enter is a new line in the field, the send button sends.
    // hardware keyboards: Ctrl/Cmd+Enter sends (Enter too on a computer).
    if (e.ctrlKey || e.metaKey || (!isMobile && !e.shiftKey)) {
      e.preventDefault();
      send();
    }
  }

  async function call(f: () => Promise<unknown>) {
    try {
      await f();
    } catch (e) {
      fail(e);
    }
  }

  const confirmStop = twoTap();

  function menuStartStop() {
    if (!running) {
      closeSheet();
      tv?.start();
      return;
    }
    confirmStop.tap("stop", () => {
      closeSheet();
      tv?.stop();
    });
  }
</script>

<div class="screen">
  <Header title={thread?.title ?? ""} onback={back}>
    {#snippet sub()}
      {#if thread}
        <span class="dot {dotClass(key)}"></span>
        <span class="st" class:hot={key !== "off" && key !== "ready" && key !== "running"}>{t().status.short[key]}</span>
        <span class="sep">·</span>
        <span class="prov {thread.provider}">{providerLabel(thread.provider)}</span>
        <span class="acc">{acc?.label ?? thread.accountId}</span>
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if thread}
        <button class="ghost icon" aria-label={t().common.menu} onclick={() => openSheet("menu")}><Icon name="more" size={20} /></button>
      {/if}
    {/snippet}
  </Header>
  <ConnBanner {dev} />

  {#if thread}
    {#if thread.waitUntil}
      <div class="waitbar">
        <Icon name="clock" size={17} />
        <div class="grow">
          {t().thread.waiting(s?.state?.accounts.find((a) => a.id === thread.limit?.accountId)?.label ?? acc?.label ?? "", fmtReset(thread.waitUntil))}
          <span class="mono">{t().thread.left(fmtIn(Math.max(0, thread.waitUntil - app.now)))}</span>
          <div class="acts">
            <button class="small" disabled={!online} onclick={() => call(() => request(dev, { t: "continue", th }))}>{t().thread.continueNow}</button>
            <button class="small ghost" disabled={!online} onclick={() => call(() => request(dev, { t: "waitCancel", th }))}>{t().common.cancel}</button>
          </div>
        </div>
      </div>
    {:else if thread.limit && app.sheet !== "limit"}
      <button class="limitbar" onclick={() => openSheet("limit")}>
        <Icon name="clock" size={17} />
        <span class="grow">{t().thread.limitBanner}</span>
        <span class="more">{t().thread.limitChoices}</span>
        <Icon name="chevronRight" size={16} />
      </button>
    {/if}

    <div class="body">
      {#key th}
        <TermView bind:this={tv} bind:running {dev} {thread} />
      {/key}
    </div>

    <KeyBar {onkey} disabled={!online || !running} />
    <div class="input">
      <textarea
        bind:this={ta}
        bind:value={text}
        rows="1"
        placeholder={t().thread.inputPlaceholder}
        autocomplete="off"
        autocapitalize="off"
        enterkeyhint="enter"
        oninput={grow}
        onkeydown={keydown}
      ></textarea>
      <button
        class="primary icon send"
        aria-label={t().thread.send}
        disabled={!text.trim() || !online || !running}
        onpointerdown={(e) => e.preventDefault()}
        onclick={send}><Icon name="send" size={20} /></button
      >
    </div>
  {:else}
    <div class="gone">
      {#if s?.state}
        <p>{t().thread.notFound}</p>
        <button onclick={back}>{t().common.back}</button>
      {:else if online || s?.conn.status === "connecting"}
        <span class="spin"></span>
      {/if}
    </div>
  {/if}
</div>

{#if thread && app.sheet === "limit" && thread.limit}
  <LimitSheet {dev} {thread} />
{:else if thread && app.sheet === "switch"}
  <SwitchSheet {dev} {thread} />
{:else if thread && app.sheet === "menu"}
  <Sheet title={thread.title}>
    <div class="menu">
      <button class="item" class:armed={confirmStop.armed === "stop"} disabled={!online} onclick={menuStartStop}>
        <Icon name={running ? "stop" : "play"} />
        {#if confirmStop.armed === "stop"}
          <span class="grow">{t().thread.stopAgain}</span><span class="note">{t().thread.stopNote}</span>
        {:else}
          {running ? t().thread.stop : t().thread.start}
        {/if}
      </button>
      <button class="item" disabled={!online} onclick={() => openSheet("switch")}>
        <Icon name="swap" />{t().thread.switchAccount}
      </button>
      <div class="item font">
        <Icon name="text" />
        <span class="grow">{t().thread.fontSize}</span>
        <button class="small" aria-label={t().thread.smaller} onclick={() => setFontSize(app.fontSize - 1)}><Icon name="minus" size={16} /></button>
        <span class="mono size">{app.fontSize}</span>
        <button class="small" aria-label={t().thread.bigger} onclick={() => setFontSize(app.fontSize + 1)}><Icon name="plus" size={16} /></button>
      </div>
    </div>
  </Sheet>
{/if}

<style>
  .screen {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .st.hot {
    color: var(--warn);
  }
  .sep {
    color: var(--line-3);
  }
  .prov {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex: none;
    font: 500 10.5px/1 var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--fg-2);
  }
  .prov::before {
    content: "";
    width: 6px;
    height: 6px;
    border-radius: 1px;
  }
  .prov.claude::before {
    background: var(--claude);
  }
  .prov.codex::before {
    background: var(--codex);
  }
  .acc {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .waitbar,
  .limitbar {
    flex: none;
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px calc(14px + var(--safe-r)) 10px calc(14px + var(--safe-l));
    background: var(--warn-soft);
    color: var(--fg);
    font-size: 14px;
    line-height: 1.45;
  }
  .waitbar > :global(svg),
  .limitbar > :global(svg:first-child) {
    color: var(--warn);
    margin-top: 1px;
  }
  .waitbar .mono {
    font-size: 12.5px;
    color: var(--fg-2);
  }
  .acts {
    display: flex;
    gap: 8px;
    margin-top: 8px;
  }
  .limitbar {
    width: 100%;
    min-height: 46px;
    align-items: center;
    border-radius: 0;
    text-align: left;
  }
  .limitbar .more {
    font-size: 13.5px;
    color: var(--warn);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .body {
    flex: 1;
    min-height: 0;
    position: relative;
  }
  .input {
    flex: none;
    display: flex;
    align-items: flex-end;
    gap: 8px;
    padding: 4px calc(8px + var(--safe-r)) calc(8px + var(--kb-safe-b, var(--safe-b))) calc(8px + var(--safe-l));
    background: var(--bg-1);
  }
  textarea {
    flex: 1;
    min-height: 44px;
    max-height: 148px;
    overflow-y: hidden;
    resize: none;
    line-height: 1.4;
    padding: 11px 12px;
    background: var(--bg-2);
  }
  .send {
    flex: none;
    width: 44px;
    min-width: 44px;
    min-height: 44px;
    color: var(--accent-ink);
  }
  .send:disabled {
    background: var(--bg-3);
    color: var(--muted);
    opacity: 1;
  }
  .gone {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    color: var(--muted);
  }
  .gone p {
    margin: 0;
  }
  .menu {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .item {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 14px;
    min-height: 54px;
    padding: 0 14px;
    background: var(--bg-2);
    border-radius: var(--radius);
    font-size: 15.5px;
  }
  .item.font {
    padding-right: 8px;
  }
  .item.armed,
  .item.armed :global(svg) {
    color: var(--err);
  }
  .item .grow {
    text-align: left;
  }
  .item .note {
    font-size: 12.5px;
    color: var(--muted);
  }
  .item :global(svg) {
    color: var(--fg-2);
  }
  .item .small {
    width: 40px;
    min-width: 40px;
    padding: 0;
    background: var(--bg-3);
  }
  .size {
    min-width: 26px;
    text-align: center;
  }
</style>
