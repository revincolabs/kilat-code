<script lang="ts">
  import Sheet from "./Sheet.svelte";
  import Icon from "./Icon.svelte";
  import { app, closeSheet, fail, request, session, toast } from "../lib/store.svelte";
  import { accountIdentity, isLimited, providerLabel } from "../lib/format";
  import { t } from "../lib/i18n/index.svelte";
  import type { RemoteAccount, ThreadMeta } from "../lib/types";

  /** Continue the thread with another account (Claude ↔ Claude: same session; ↔ ChatGPT: history handed over). */
  let { dev, thread }: { dev: string; thread: ThreadMeta } = $props();

  let busy = $state<string | null>(null);
  const accounts = $derived(session(dev)?.state?.accounts ?? []);

  async function pick(a: RemoteAccount) {
    if (a.id === thread.accountId) return closeSheet();
    const sameProvider = a.provider === thread.provider;
    busy = a.id;
    try {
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
            reason: "manual",
          },
        },
        30_000,
      );
      toast({
        text: sameProvider ? t().switcher.movedAccount(a.label) : t().switcher.movedProvider(providerLabel(a.provider), a.label),
        tone: "ok",
      });
      closeSheet();
    } catch (e) {
      fail(e);
    } finally {
      busy = null;
    }
  }
</script>

<Sheet title={t().switcher.title}>
  {#if thread.status === "running"}
    <p class="warn"><Icon name="alert" size={16} />{t().switcher.runningNote}</p>
  {/if}
  {#each ["claude", "codex"] as const as p (p)}
    {@const list = accounts.filter((a) => a.provider === p)}
    {#if list.length}
      <h3 class="label">{p === "claude" ? t().switcher.claudeGroup : t().switcher.codexGroup}</h3>
      {#each list as a (a.id)}
        {@const cur = a.id === thread.accountId}
        <button class="acc" class:cur disabled={!!busy || (!a.ready && !cur)} onclick={() => pick(a)}>
          <span class="sq {a.provider}"></span>
          <span class="main">
            <span class="name">{busy === a.id ? t().limit.moving : a.label}</span>
            <span class="id">
              {a.ready ? accountIdentity(a) || "—" : t().limit.notSignedIn}{isLimited(a, app.now) ? " · limit" : ""}
            </span>
          </span>
          {#if cur}<span class="now"><Icon name="check" size={16} />{t().switcher.current}</span>{/if}
        </button>
      {/each}
    {/if}
  {/each}
</Sheet>

<style>
  .warn {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    margin: 4px 0 12px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--warn-soft);
    font-size: 14px;
    line-height: 1.45;
  }
  .warn :global(svg) {
    color: var(--warn);
    margin-top: 2px;
  }
  h3 {
    margin: 14px 0 8px;
    font-weight: 500;
  }
  h3:first-child {
    margin-top: 4px;
  }
  .acc {
    position: relative;
    width: 100%;
    justify-content: flex-start;
    gap: 12px;
    min-height: 58px;
    margin-bottom: 8px;
    padding: 10px 14px;
    text-align: left;
    white-space: normal;
  }
  .acc.cur {
    background: var(--bg-3);
  }
  .acc.cur::before {
    content: "";
    position: absolute;
    left: 0;
    top: 12px;
    bottom: 12px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
  }
  .sq {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 2px;
  }
  .sq.claude {
    background: var(--claude);
  }
  .sq.codex {
    background: var(--codex);
  }
  .main {
    flex: 1;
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
  .now {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
    font-size: 12.5px;
    color: var(--fg-2);
  }
</style>
