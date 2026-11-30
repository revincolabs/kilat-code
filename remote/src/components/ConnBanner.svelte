<script lang="ts">
  import { forget, navigate, retryNow, session } from "../lib/store.svelte";
  import { t } from "../lib/i18n/index.svelte";

  /** Shown under the header while the computer isn't connected. */
  let { dev }: { dev: string } = $props();

  const info = $derived(session(dev)?.conn);
  let tick = $state(Date.now());
  $effect(() => {
    if (info?.status !== "retrying" || !info.retryAt) return;
    const iv = setInterval(() => (tick = Date.now()), 1000);
    return () => clearInterval(iv);
  });
  const secs = $derived(info?.retryAt ? Math.max(0, Math.ceil((info.retryAt - tick) / 1000)) : 0);
  const reason = $derived(info?.code ? (t().conn.reasons[info.code] ?? info.code) : "");
</script>

{#if info && info.status !== "online" && info.status !== "idle"}
  <div class="banner" class:bad={info.status === "failed"} role="status" aria-live="polite">
    {#if info.status === "failed"}
      <p>{reason}</p>
      <div class="acts">
        <button class="small primary" onclick={() => navigate({ screen: "pair" })}>{t().conn.pairAgain}</button>
        <button class="small" onclick={() => forget(dev)}>{t().conn.forget}</button>
      </div>
    {:else}
      <div class="line">
        <span class="spin"></span>
        <b>{info.wasOnline ? t().conn.reconnecting : t().conn.connecting}</b>
        <span class="spacer"></span>
        {#if info.status === "retrying"}
          <button class="small" onclick={() => retryNow(dev)}>{t().conn.retryNow}</button>
        {/if}
      </div>
      {#if info.status === "retrying" && reason}
        <p>
          {reason}
          {#if secs > 0}<span class="mono when">{t().conn.retryIn(secs)}</span>{/if}
        </p>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .banner {
    flex: none;
    padding: 10px calc(16px + var(--safe-r)) 12px calc(16px + var(--safe-l));
    background: var(--warn-soft);
    font-size: 14px;
  }
  .banner.bad {
    background: var(--err-soft);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 34px;
  }
  b {
    font-weight: 600;
  }
  p {
    margin: 4px 0 0;
    color: var(--fg-2);
    line-height: 1.45;
  }
  .bad p {
    margin: 0 0 10px;
  }
  .when {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  .acts {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
