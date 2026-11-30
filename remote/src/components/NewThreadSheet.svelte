<script lang="ts">
  import { untrack } from "svelte";
  import Sheet from "./Sheet.svelte";
  import { autoStart } from "../lib/autostart";
  import { fail, navigate, request, session } from "../lib/store.svelte";
  import { accountIdentity, isLimited } from "../lib/format";
  import { t } from "../lib/i18n/index.svelte";
  import type { Mode, Provider, ThreadMeta } from "../lib/types";

  let { dev }: { dev: string } = $props();

  const st = $derived(session(dev)?.state);

  // defaults: whatever was used last (like the desktop)
  const last = untrack(() => [...(st?.threads ?? [])].sort((a, b) => b.updatedAt - a.updatedAt)[0]);
  let projectId = $state(untrack(() => last?.projectId ?? st?.projects[0]?.id ?? ""));
  let provider = $state<Provider>(last?.provider ?? "claude");
  let accountId = $state(last?.accountId ?? "");
  let model = $state(last?.model ?? "");
  let mode = $state<Mode>(last?.mode ?? "full");
  let busy = $state(false);

  const accounts = $derived((st?.accounts ?? []).filter((a) => a.provider === provider));
  const models = $derived(
    provider === "claude" ? (st?.claudeModels ?? []).map((m) => ({ id: m, name: m })) : (st?.codexModels ?? []),
  );

  function pickProvider(p: Provider) {
    if (p === provider) return;
    provider = p;
    const same = (st?.threads ?? []).filter((x) => x.provider === p).sort((a, b) => b.updatedAt - a.updatedAt)[0];
    const accs = (st?.accounts ?? []).filter((a) => a.provider === p);
    accountId = same && accs.some((a) => a.id === same.accountId) ? same.accountId : (accs.find((a) => a.ready)?.id ?? accs[0]?.id ?? "");
    model = same?.model ?? "";
  }

  $effect(() => {
    // keep a valid account selected
    if (!accounts.some((a) => a.id === accountId)) accountId = accounts.find((a) => a.ready)?.id ?? accounts[0]?.id ?? "";
  });

  async function create() {
    busy = true;
    try {
      const meta = await request<ThreadMeta>(dev, { t: "newThread", projectId, provider, accountId, model, mode }, 30_000);
      const s = session(dev)?.state;
      if (s && meta?.id && !s.threads.some((x) => x.id === meta.id)) s.threads.unshift(meta);
      if (meta?.id) {
        autoStart.add(meta.id);
        navigate({ screen: "thread", dev, th: meta.id });
      }
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }
</script>

<Sheet title={t().newThread.title}>
  <div class="form">
    <label>
      <span>{t().newThread.project}</span>
      <select bind:value={projectId}>
        {#each st?.projects ?? [] as p (p.id)}
          <option value={p.id}>{p.name}</option>
        {/each}
      </select>
    </label>

    <div class="field">
      <span>{t().newThread.agent}</span>
      <div class="seg" role="radiogroup" aria-label={t().newThread.agent}>
        {#each ["claude", "codex"] as const as p (p)}
          <button role="radio" aria-checked={provider === p} class:on={provider === p} onclick={() => pickProvider(p)}>
            <span class="sq {p}"></span>{p === "claude" ? t().common.claude : t().common.chatgpt}
          </button>
        {/each}
      </div>
    </div>

    <label>
      <span>{t().newThread.account}</span>
      {#if accounts.length}
        <select bind:value={accountId}>
          {#each accounts as a (a.id)}
            <option value={a.id} disabled={!a.ready}>
              {a.label}{accountIdentity(a) ? ` · ${accountIdentity(a)}` : ""}{!a.ready ? ` · ${t().limit.notSignedIn}` : isLimited(a) ? " · limit" : ""}
            </option>
          {/each}
        </select>
      {:else}
        <p class="note">{t().newThread.noAccounts}</p>
      {/if}
    </label>

    <div class="two">
      <label>
        <span>{t().newThread.model}</span>
        <select bind:value={model}>
          <option value="">{t().newThread.defaultModel}</option>
          {#each models as m (m.id)}
            <option value={m.id}>{m.name || m.id}</option>
          {/each}
          {#if model && !models.some((m) => m.id === model)}<option value={model}>{model}</option>{/if}
        </select>
      </label>
      <label>
        <span>{t().newThread.mode}</span>
        <select bind:value={mode}>
          {#each ["full", "cli", "ask", "plan"] as const as m (m)}
            <option value={m}>{t().newThread.modes[m]}</option>
          {/each}
        </select>
      </label>
    </div>

    <button class="primary wide go" disabled={busy || !projectId || !accountId} onclick={create}>
      {#if busy}<span class="spin"></span>{t().newThread.creating}{:else}{t().newThread.create}{/if}
    </button>
  </div>
</Sheet>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  label,
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  label > span,
  .field > span {
    font-size: 13px;
    color: var(--muted);
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .seg {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
    padding: 4px;
    background: var(--bg-2);
    border-radius: var(--radius);
  }
  .seg button {
    min-height: 40px;
    background: transparent;
    border-radius: var(--radius-sm);
    color: var(--fg-2);
  }
  .seg button.on {
    background: var(--bg-4);
    color: var(--fg);
    font-weight: 600;
  }
  .sq {
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .sq.claude {
    background: var(--claude);
  }
  .sq.codex {
    background: var(--codex);
  }
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 14px;
  }
  .go {
    margin-top: 6px;
    min-height: 50px;
    font-size: 16px;
  }
</style>
