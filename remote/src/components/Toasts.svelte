<script lang="ts">
  import Icon from "./Icon.svelte";
  import { app, dismissToast } from "../lib/store.svelte";
  import { t } from "../lib/i18n/index.svelte";
</script>

<!-- lists: at the bottom; a thread (key bar + input at the bottom): under the header -->
<div class="toasts" class:bottom={app.view.screen !== "thread"} aria-live="polite">
  {#each app.toasts as x (x.id)}
    <div class="toast {x.tone}">
      <span class="dot" class:ok={x.tone === "ok"} class:warn={x.tone === "warn"} class:err={x.tone === "err"}></span>
      <div class="txt">
        <div class="main">{x.text}</div>
        {#if x.sub}<div class="sub">{x.sub}</div>{/if}
      </div>
      {#if x.action}
        <button
          class="small"
          onclick={() => {
            x.action?.run();
            dismissToast(x.id);
          }}>{x.action.label}</button
        >
      {/if}
      <button class="ghost icon close" aria-label={t().common.close} onclick={() => dismissToast(x.id)}><Icon name="x" size={16} /></button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: absolute;
    top: calc(62px + var(--safe-t));
    left: calc(10px + var(--safe-l));
    right: calc(10px + var(--safe-r));
    z-index: 40;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    pointer-events: none;
  }
  .toasts.bottom {
    top: auto;
    bottom: calc(14px + var(--kb-safe-b, var(--safe-b)));
    flex-direction: column-reverse;
  }
  .toast {
    pointer-events: auto;
    width: min(520px, 100%);
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 4px 8px 14px;
    background: var(--bg-3);
    border-radius: var(--radius);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
    font-size: 14px;
  }
  .txt {
    flex: 1;
    min-width: 0;
  }
  .main {
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .sub {
    margin-top: 1px;
    font-size: 12.5px;
    color: var(--fg-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .toast button.small {
    background: var(--bg-4);
  }
  .close {
    width: 36px;
    min-width: 36px;
    min-height: 36px;
  }
</style>
