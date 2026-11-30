<script lang="ts">
  import Header from "./Header.svelte";
  import Icon from "./Icon.svelte";
  import ConnBanner from "./ConnBanner.svelte";
  import NewThreadSheet from "./NewThreadSheet.svelte";
  import { app, back, computer, forget, navigate, openSheet, openThread, session } from "../lib/store.svelte";
  import { ago, providerLabel } from "../lib/format";
  import { dotClass, statusKey } from "../lib/status";
  import { twoTap } from "../lib/twotap.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import type { ThreadMeta } from "../lib/types";

  let { dev }: { dev: string } = $props();

  const s = $derived(session(dev));
  const st = $derived(s?.state ?? null);
  const online = $derived(s?.conn.status === "online");
  const name = $derived(s?.welcome?.name ?? computer(dev)?.name ?? "");
  const multi = $derived(app.computers.length > 1);
  let menu = $state(false);
  const forgetTap = twoTap();
  $effect(() => {
    if (!menu) forgetTap.reset();
  });

  /** per project: pinned first, then the latest; archived hidden */
  const groups = $derived.by(() => {
    if (!st) return [];
    return st.projects.map((p) => {
      const all = st.threads.filter((x) => x.projectId === p.id).sort((a, b) => b.updatedAt - a.updatedAt);
      const visible = all.filter((x) => !x.archived);
      return {
        project: p,
        threads: [...visible.filter((x) => x.pinned), ...visible.filter((x) => !x.pinned)],
        archived: all.length - visible.length,
      };
    });
  });

  function accountLabel(x: ThreadMeta): string {
    return st?.accounts.find((a) => a.id === x.accountId)?.label ?? x.accountId;
  }

  function connText(): string {
    const c = s?.conn;
    if (!c || c.status === "online") return t().conn.online;
    if (c.status === "failed") return t().conn.notConnected;
    return c.wasOnline ? t().conn.reconnecting : t().conn.connecting;
  }
</script>

<svelte:window onclick={() => (menu = false)} />

<div class="screen">
  <Header title={name} onback={multi ? back : undefined}>
    {#snippet sub()}
      <span class="dot" class:ok={online} class:warn={!online && s?.conn.status !== "failed"} class:err={s?.conn.status === "failed"}></span>
      <span>{connText()}</span>
    {/snippet}
    {#snippet actions()}
      <div class="menu-wrap">
        <button
          class="ghost icon"
          aria-label={t().common.menu}
          aria-expanded={menu}
          onclick={(e) => {
            e.stopPropagation();
            menu = !menu;
          }}><Icon name="more" size={20} /></button
        >
        {#if menu}
          <div class="menu" role="menu">
            {#if multi}
              <button class="ghost" role="menuitem" onclick={() => navigate({ screen: "computers" })}><Icon name="computer" />{t().threads.computers}</button>
            {/if}
            <button class="ghost" role="menuitem" onclick={() => navigate({ screen: "pair" })}><Icon name="plus" />{t().threads.pairAnother}</button>
            <button
              class="ghost danger"
              role="menuitem"
              onclick={(e) => {
                // the first tap arms it: keep the menu open for the second
                if (forgetTap.armed !== "forget") e.stopPropagation();
                forgetTap.tap("forget", () => forget(dev));
              }}
              ><Icon name="trash" />
              {#if forgetTap.armed === "forget"}
                <span class="two"><b>{t().computers.forgetAgain}</b><span>{t().computers.forgetNote}</span></span>
              {:else}
                {t().conn.forget}
              {/if}
            </button>
          </div>
        {/if}
      </div>
    {/snippet}
  </Header>
  <ConnBanner {dev} />

  <div class="scroll">
    {#if st}
      <button class="primary wide new" disabled={!online || !st.projects.length} onclick={() => openSheet("new")}>
        <Icon name="plus" size={18} />{t().threads.newThread}
      </button>
      {#if !st.projects.length}
        <p class="empty">{t().threads.noProjects}</p>
      {/if}
      {#each groups as g (g.project.id)}
        <section>
          <h2 class="label" title={g.project.path}>{g.project.name}</h2>
          {#each g.threads as x (x.id)}
            {@const k = statusKey(x)}
            <button class="row" onclick={() => openThread(dev, x.id)}>
              <span class="dot {dotClass(k)}" title={t().status.long[k]}></span>
              <span class="main">
                <span class="title">{x.title}</span>
                <span class="sub">
                  <span class="prov {x.provider}">{providerLabel(x.provider)}</span>
                  <span class="acc">{accountLabel(x)}</span>
                  {#if k !== "off" && k !== "ready"}<span class="st {k}">{t().status.short[k]}</span>{/if}
                </span>
              </span>
              {#if k === "limited" || k === "waiting"}<span class="flag"><Icon name="clock" size={15} /></span>{/if}
              <span class="when mono">{ago(x.updatedAt, app.now)}</span>
            </button>
          {:else}
            <p class="empty small">{t().threads.empty}</p>
          {/each}
          {#if g.archived}<p class="archived">{t().threads.archived(g.archived)}</p>{/if}
        </section>
      {/each}
    {:else if s?.conn.status !== "failed"}
      <p class="loading"><span class="spin"></span>{t().threads.waitingState}</p>
    {/if}
  </div>
</div>

{#if app.sheet === "new" && st}
  <NewThreadSheet {dev} />
{/if}

<style>
  .screen {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 12px calc(10px + var(--safe-r)) calc(24px + var(--safe-b)) calc(10px + var(--safe-l));
  }
  .new {
    min-height: 48px;
    font-size: 16px;
    margin-bottom: 6px;
  }
  section {
    margin-top: 18px;
  }
  h2 {
    margin: 0 0 6px;
    padding: 0 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .row {
    width: 100%;
    justify-content: flex-start;
    gap: 12px;
    min-height: 62px;
    padding: 8px 12px 8px 14px;
    background: transparent;
    text-align: left;
    border-radius: var(--radius);
  }
  .row:active {
    background: var(--bg-2);
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .title {
    font-size: 15.5px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    font-size: 13px;
    color: var(--muted);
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
    white-space: nowrap;
  }
  .st {
    flex: none;
    color: var(--warn);
  }
  .st.running {
    color: var(--accent);
  }
  .flag {
    color: var(--warn);
  }
  .when {
    flex: none;
    min-width: 26px;
    text-align: right;
    font-size: 12px;
    color: var(--muted);
  }
  .empty {
    margin: 16px 8px;
    color: var(--muted);
    font-size: 14px;
    line-height: 1.5;
  }
  .empty.small {
    margin: 6px 14px 10px;
    font-size: 13.5px;
  }
  .archived {
    margin: 2px 14px 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .loading {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 24px 12px;
    color: var(--muted);
  }
  .menu-wrap {
    position: relative;
  }
  .menu {
    position: absolute;
    right: 4px;
    top: 46px;
    z-index: 30;
    min-width: 240px;
    max-width: min(300px, calc(100vw - 24px));
    padding: 6px;
    display: flex;
    flex-direction: column;
    background: var(--bg-2);
    border-radius: var(--radius);
    box-shadow: var(--shadow-pop);
  }
  .menu button {
    justify-content: flex-start;
    gap: 12px;
    min-height: 46px;
    color: var(--fg);
  }
  .menu button.danger {
    color: var(--err);
  }
  .two {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 0;
    white-space: normal;
    text-align: left;
  }
  .two b {
    font-weight: 600;
  }
  .two span {
    font-size: 12.5px;
    color: var(--muted);
  }
</style>
