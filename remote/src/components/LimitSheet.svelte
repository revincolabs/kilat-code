<script lang="ts">
  import Sheet from "./Sheet.svelte";
  import Icon from "./Icon.svelte";
  import { app, closeSheet, fail, request, session, toast } from "../lib/store.svelte";
  import { accountIdentity, fmtIn, fmtReset, isLimited, providerLabel, resetFor } from "../lib/format";
  import { t } from "../lib/i18n/index.svelte";
  import type { RemoteAccount, ThreadMeta } from "../lib/types";

  /** The desktop's LimitDialog choices, as a sheet. */
  let { dev, thread }: { dev: string; thread: ThreadMeta } = $props();

  let busy = $state<string | null>(null);
  const st = $derived(session(dev)?.state);
  const limit = $derived(thread.limit!);
  const limitedAcc = $derived(st?.accounts.find((a) => a.id === limit.accountId));
  const reset = $derived(resetFor(limit, limitedAcc, app.now));
  const claudeOthers = $derived((st?.accounts ?? []).filter((a) => a.provider === "claude" && a.id !== limit.accountId));
  const codexOthers = $derived((st?.accounts ?? []).filter((a) => a.provider === "codex" && a.id !== limit.accountId));

  async function run(key: string, f: () => Promise<unknown>) {
    busy = key;
    try {
      await f();
      closeSheet();
    } catch (e) {
      fail(e);
    } finally {
      busy = null;
    }
  }

  const waitUntil = (until: number) => run("wait", () => request(dev, { t: "wait", th: thread.id, until }));

  function moveTo(a: RemoteAccount) {
    const sameProvider = a.provider === thread.provider;
    run(a.id, async () => {
      await request(
        dev,
        {
          t: "switch",
          req: {
            threadId: thread.id,
            provider: a.provider,
            accountId: a.id,
            model: sameProvider ? thread.model : "",
            mode: thread.mode,
            reason: "limit",
          },
        },
        30_000,
      );
      toast({
        text: sameProvider ? t().switcher.movedAccount(a.label) : t().switcher.movedProvider(providerLabel(a.provider), a.label),
        tone: "ok",
      });
    });
  }

  function usageText(a: RemoteAccount): string {
    if (isLimited(a, app.now)) return t().limit.limitedUntil(fmtReset(a.limitedUntil));
    const w = a.usage?.windows ?? [];
    return w.length ? w.slice(0, 2).map((x) => `${t().fmt.window(x.label)} ${Math.round(x.usedPercent)}%`).join(" · ") : "";
  }
</script>

{#snippet choice(a: RemoteAccount)}
  <button class="acc" class:hot={isLimited(a, app.now)} disabled={!!busy || !a.ready} onclick={() => moveTo(a)}>
    <span class="main">
      <span class="name">{busy === a.id ? t().limit.moving : a.label}</span>
      <span class="id">{a.ready ? accountIdentity(a) || "—" : t().limit.notSignedIn}</span>
      {#if usageText(a)}<span class="use mono">{usageText(a)}</span>{/if}
    </span>
    <Icon name="chevronRight" size={18} />
  </button>
{/snippet}

<Sheet title={t().limit.title(providerLabel(limit.provider), limitedAcc?.label ?? limit.accountId)}>
  {#if limit.message}<p class="msg mono">{limit.message}</p>{/if}

  <section>
    <h3><span class="step-n">1</span>{t().limit.wait}</h3>
    {#if reset}
      <button class="primary wide big" disabled={!!busy} onclick={() => waitUntil(reset + 60_000)}>
        <Icon name="clock" size={17} />
        <span class="grow">{t().limit.waitUntil(fmtReset(reset))}</span>
        <span class="mono left">{t().limit.left(fmtIn(reset - app.now))}</span>
      </button>
    {:else}
      <p class="note">{t().limit.unknownReset}</p>
    {/if}
    <div class="quick">
      {#each [30, 60, 180, 300] as min (min)}
        <button class="small" disabled={!!busy} onclick={() => waitUntil(Date.now() + min * 60_000)}>
          {min < 60 ? t().limit.minutes(min) : t().limit.hours(min / 60)}
        </button>
      {/each}
    </div>
    <button class="small ghost cont" disabled={!!busy} onclick={() => run("continue", () => request(dev, { t: "continue", th: thread.id }))}>
      <Icon name="play" size={14} />{t().limit.continueNow}
    </button>
  </section>

  <section>
    <h3><span class="step-n">2</span>{t().limit.otherClaude}</h3>
    <p class="why">{t().limit.sameSession}</p>
    {#each claudeOthers as a (a.id)}
      {@render choice(a)}
    {:else}
      <p class="note">{t().limit.noOtherClaude}</p>
    {/each}
  </section>

  <section>
    <h3><span class="step-n">3</span>{t().limit.toChatgpt}</h3>
    <p class="why">{t().limit.historyHandedOver}</p>
    {#each codexOthers as a (a.id)}
      {@render choice(a)}
    {:else}
      <p class="note">{t().limit.noOtherChatgpt}</p>
    {/each}
  </section>

  <div class="foot">
    <button class="ghost small" disabled={!!busy} onclick={() => run("dismiss", () => request(dev, { t: "dismissLimit", th: thread.id }))}>
      {t().limit.dismiss}
    </button>
  </div>
</Sheet>

<style>
  .msg {
    margin: 0 0 6px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  section {
    padding: 14px 0 4px;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .why {
    margin: 4px 0 10px 32px;
    font-size: 13px;
    color: var(--muted);
  }
  section > h3 + .big,
  section > h3 + .note {
    margin-top: 12px;
  }
  .big {
    min-height: 50px;
    justify-content: flex-start;
    padding: 0 14px;
    gap: 10px;
  }
  .grow {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: left;
  }
  .left {
    font-size: 12px;
    font-weight: 500;
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }
  .cont {
    margin-top: 6px;
    padding-left: 4px;
    color: var(--fg-2);
  }
  .note {
    margin: 0;
    font-size: 14px;
    color: var(--muted);
    line-height: 1.45;
  }
  .acc {
    width: 100%;
    justify-content: space-between;
    gap: 12px;
    min-height: 60px;
    margin-bottom: 8px;
    padding: 10px 12px 10px 14px;
    text-align: left;
    white-space: normal;
  }
  .main {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name {
    font-weight: 600;
  }
  .id {
    font-size: 13px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .use {
    font-size: 11.5px;
    color: var(--fg-2);
  }
  .acc.hot .use {
    color: var(--warn);
  }
  .acc :global(svg) {
    color: var(--muted);
  }
  .foot {
    padding-top: 10px;
    border-top: 1px solid var(--line);
    margin-top: 8px;
  }
  .foot button {
    color: var(--muted);
    padding-left: 4px;
  }
</style>
