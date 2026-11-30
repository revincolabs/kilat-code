<script lang="ts">
  import Header from "./Header.svelte";
  import Icon from "./Icon.svelte";
  import { app, forget, navigate } from "../lib/store.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import { twoTap } from "../lib/twotap.svelte";
  import type { Computer } from "../lib/pairing";

  function state(c: Computer): { cls: string; text: string } {
    const s = app.sessions[c.dev];
    const info = s?.conn;
    if (!info) return { cls: "", text: t().conn.notConnected };
    if (info.status === "online") return { cls: "ok", text: t().conn.online };
    if (info.status === "failed") return { cls: "err", text: t().conn.reasons[info.code ?? ""] ?? info.code ?? "" };
    if (info.status === "connecting" || info.status === "retrying")
      return { cls: "warn", text: info.wasOnline ? t().conn.reconnecting : t().conn.connecting };
    return { cls: "", text: t().conn.notConnected };
  }

  function threads(c: Computer): number {
    return app.sessions[c.dev]?.state?.threads.filter((x) => !x.archived).length ?? 0;
  }

  // the trash button arms "forget"; the second tap (on it or the strip) forgets
  const removeTap = twoTap();
</script>

<div class="screen">
  <Header title={t().computers.title} brand />
  <div class="scroll">
    <ul>
      {#each app.computers as c (c.dev)}
        {@const st = state(c)}
        <li>
          <button class="row" onclick={() => navigate({ screen: "threads", dev: c.dev })}>
            <span class="ic"><Icon name="computer" size={20} /></span>
            <span class="main">
              <span class="name">{c.name}</span>
              <span class="sub"><span class="dot {st.cls}"></span><span class="st">{st.text}</span></span>
              <span class="meta mono">{(app.sessions[c.dev]?.conn.host ?? c.lastHost ?? c.hosts[0])}:{c.port}{app.sessions[c.dev]?.state ? ` · ${t().computers.threads(threads(c))}` : ""}</span>
            </span>
            <Icon name="chevronRight" size={18} />
          </button>
          <button class="ghost icon del" class:armed={removeTap.armed === c.dev} aria-label={t().computers.remove} onclick={() => removeTap.tap(c.dev, () => forget(c.dev))}
            ><Icon name="trash" size={18} /></button
          >
        </li>
        {#if removeTap.armed === c.dev}
          <li class="arm">
            <p>{t().computers.forgetNote}</p>
            <button class="small danger" onclick={() => removeTap.tap(c.dev, () => forget(c.dev))}>{t().computers.forgetAgain}</button>
          </li>
        {/if}
      {/each}
    </ul>
    <button class="wide add" onclick={() => navigate({ screen: "pair" })}><Icon name="plus" size={18} />{t().computers.add}</button>
  </div>
</div>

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
    padding: 12px calc(12px + var(--safe-r)) calc(24px + var(--safe-b)) calc(12px + var(--safe-l));
  }
  ul {
    list-style: none;
    margin: 0 0 12px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  li {
    display: flex;
    align-items: stretch;
    gap: 4px;
  }
  .row {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    gap: 14px;
    padding: 12px 12px 12px 14px;
    text-align: left;
    white-space: normal;
    border-radius: var(--radius);
  }
  .ic {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    flex: none;
    border-radius: var(--radius);
    background: var(--bg-3);
    color: var(--fg-2);
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .name {
    font-weight: 600;
    font-size: 16px;
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13.5px;
    color: var(--fg-2);
  }
  .st {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 11.5px;
    color: var(--muted);
  }
  .row > :global(svg) {
    color: var(--muted);
  }
  .del {
    align-self: center;
    color: var(--muted);
  }
  .del.armed {
    color: var(--err);
  }
  .arm {
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    margin: -2px 0 6px;
    padding: 10px 14px 12px;
    border-radius: var(--radius);
    background: var(--err-soft);
  }
  .arm p {
    margin: 0;
    font-size: 13.5px;
    color: var(--fg-2);
    line-height: 1.45;
  }
  .arm button {
    background: var(--bg-3);
  }
  .add {
    min-height: 48px;
  }
</style>
