<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { closeSheet } from "../lib/store.svelte";
  import { t } from "../lib/i18n/index.svelte";

  /** A bottom sheet. Back (Android button, browser) and a tap outside close it. */
  let { title, children, onclose = closeSheet }: { title: string; children: Snippet; onclose?: () => void } = $props();

  // drag the handle down to close
  let dy = $state(0);
  let startY: number | null = null;
  function down(e: PointerEvent) {
    startY = e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (startY !== null) dy = Math.max(0, e.clientY - startY);
  }
  function up() {
    if (startY === null) return;
    startY = null;
    if (dy > 80) onclose();
    dy = 0;
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="veil" onclick={onclose}>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="sheet" role="dialog" aria-label={title} tabindex="-1" style:transform={dy ? `translateY(${dy}px)` : undefined} onclick={(e) => e.stopPropagation()}>
    <div class="head" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
      <span class="grab"></span>
      <b>{title}</b>
      <button class="ghost icon" aria-label={t().common.close} onclick={onclose} onpointerdown={(e) => e.stopPropagation()}><Icon name="x" size={20} /></button>
    </div>
    <div class="body">
      {@render children()}
    </div>
  </div>
</div>

<style>
  .veil {
    position: absolute;
    inset: 0;
    z-index: 20;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    background: rgba(10, 10, 9, 0.66);
  }
  .sheet {
    position: relative;
    width: min(560px, 100%);
    margin: 0 auto;
    max-height: calc(100% - 40px - var(--safe-t));
    display: flex;
    flex-direction: column;
    background: var(--bg-1);
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    box-shadow: var(--shadow-pop);
    outline: none;
  }
  .head {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 56px;
    padding: 8px 6px 0 20px;
    touch-action: none;
  }
  .grab {
    position: absolute;
    top: 7px;
    left: 50%;
    width: 36px;
    height: 4px;
    margin-left: -18px;
    border-radius: 2px;
    background: var(--line-2);
  }
  .head b {
    flex: 1;
    min-width: 0;
    padding: 10px 0 6px;
    font-size: 16.5px;
    font-weight: 600;
    line-height: 1.3;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .body {
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 4px calc(20px + var(--safe-r)) calc(20px + var(--safe-b)) calc(20px + var(--safe-l));
  }
</style>
