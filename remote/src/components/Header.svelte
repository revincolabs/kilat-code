<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n/index.svelte";

  /** Top bar of a screen: back, title (+ a line under it), actions on the right. */
  let {
    title,
    onback,
    sub,
    actions,
    brand = false,
  }: { title: string; onback?: () => void; sub?: Snippet; actions?: Snippet; brand?: boolean } = $props();
</script>

<header>
  {#if onback}
    <button class="ghost icon" aria-label={t().common.back} onclick={onback}><Icon name="back" size={22} /></button>
  {:else}
    <span class="pad"></span>
  {/if}
  <div class="titles">
    <div class="title">
      {#if brand}<svg class="bolt" viewBox="0 0 24 24" aria-hidden="true"><path d="M13.5 2L4 14h7l-1.5 8L20 9.5h-7.2z" /></svg>{/if}
      <span>{title}</span>
    </div>
    {#if sub}<div class="sub">{@render sub()}</div>{/if}
  </div>
  {#if actions}<div class="actions">{@render actions()}</div>{:else}<span class="pad"></span>{/if}
</header>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    min-height: 56px;
    padding: var(--safe-t) calc(4px + var(--safe-r)) 0 calc(4px + var(--safe-l));
    box-sizing: content-box;
    background: var(--bg-1);
  }
  .pad {
    width: 10px;
    flex: none;
  }
  .titles {
    flex: 1;
    min-width: 0;
    padding: 6px 4px;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 17px;
    font-weight: 600;
    letter-spacing: -0.015em;
    line-height: 1.25;
  }
  .title span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bolt {
    width: 17px;
    height: 17px;
    flex: none;
    fill: var(--accent);
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    margin-top: 2px;
    font-size: 12.5px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
  }
  .actions {
    display: flex;
    align-items: center;
    flex: none;
  }
  /* phone in landscape: room for the terminal */
  @media (max-height: 500px) {
    header {
      min-height: 46px;
    }
    .titles {
      display: flex;
      align-items: baseline;
      gap: 12px;
      padding: 4px;
    }
    .title {
      font-size: 15.5px;
      min-width: 0;
    }
    .sub {
      margin-top: 0;
      flex: 0 1 auto;
    }
  }
</style>
