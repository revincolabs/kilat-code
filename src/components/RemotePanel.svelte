<script lang="ts">
  import { onDestroy } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Icon from "./Icon.svelte";
  import type { RemoteDevice } from "../lib/api";
  import { fail, toast } from "../lib/state.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import { fmtCountdown, fmtPast, fmtReset } from "../lib/format";
  import {
    remote,
    DEFAULT_PORT,
    setRemote,
    pairPhone,
    closePair,
    revokeDevice,
    renameDevice,
    deviceName,
    isTailscale,
  } from "../lib/remote.svelte";

  /**
   * The "Phone / Remote" tab of Accounts & Settings: turn Kilat Remote on,
   * pair a phone with a QR code, and manage paired phones.
   */
  const DL = "https://github.com/revincolabs/kilat-code/releases/latest/download";
  const APK = `${DL}/KilatRemote_android.apk`;
  const IPA = `${DL}/KilatRemote_ios.ipa`;

  const status = $derived(remote.status);
  const enabled = $derived(!!status?.enabled);
  const port = $derived(status?.port ?? DEFAULT_PORT);

  let portText = $state("");
  $effect(() => {
    portText = String(port);
  });

  const line = $derived.by(() => {
    if (!status?.enabled) return { kind: "off", text: t().remote.off };
    if (status.running) return { kind: "ok", text: t().remote.listening(status.port) };
    if (status.error) return { kind: "err", text: t().remote.failed(status.error) };
    return { kind: "wait", text: t().remote.starting };
  });

  function toggle() {
    setRemote(!enabled, port);
  }

  function savePort() {
    const n = Number(portText.trim());
    if (!Number.isInteger(n) || n < 1024 || n > 65535) {
      toast(t().remote.portInvalid, "warn");
      portText = String(port);
      return;
    }
    if (n !== port) setRemote(enabled, n);
  }

  // ------------------------------------------------------------ pairing

  const pair = $derived(remote.pair);
  const pairDev = $derived(pair ? status?.devices.find((d) => d.id === pair.deviceId) : undefined);
  let now = $state(Date.now());
  $effect(() => {
    if (!pair) return;
    now = Date.now();
    const iv = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(iv);
  });
  /** none: no QR yet · qr: waiting for the phone · done: it paired · expired: too late or cancelled */
  const pairState = $derived(
    !pair ? "none" : pairDev && (pairDev.paired || pairDev.connected) ? "done" : !pairDev || now >= pair.expiresAt ? "expired" : "qr",
  );

  async function copyLink() {
    if (!pair) return;
    try {
      await navigator.clipboard.writeText(pair.url);
      toast(t().remote.copied, "ok");
    } catch (e) {
      fail(e);
    }
  }

  onDestroy(() => {
    // A QR code that is still valid stays until it's used or cancelled.
    if (pairState === "done") remote.pair = null;
    else if (pairState === "expired") closePair();
  });

  // ------------------------------------------------------------ devices

  const devices = $derived(
    (status?.devices ?? [])
      .filter((d) => !(pairState === "qr" && d.id === pair?.deviceId))
      .filter((d) => d.paired || (d.expiresAt ?? 0) > Date.now())
      .sort((a, b) => rank(a) - rank(b) || (b.lastSeen ?? b.createdAt) - (a.lastSeen ?? a.createdAt)),
  );
  const pairedCount = $derived((status?.devices ?? []).filter((d) => d.paired).length);
  let confirming = $state<string | null>(null);

  function rank(d: RemoteDevice) {
    return d.connected ? 0 : d.paired ? 1 : 2;
  }

  function seen(d: RemoteDevice) {
    if (!d.paired) return t().remote.pending(fmtReset(d.expiresAt));
    if (d.connected) return t().remote.connectedNow;
    return d.lastSeen ? t().remote.lastSeen(fmtPast(d.lastSeen)) : t().remote.neverSeen;
  }

  async function rename(d: RemoteDevice, input: HTMLInputElement) {
    const name = input.value.trim();
    if (!name || name === d.name) {
      input.value = d.name;
      return;
    }
    if (await renameDevice(d.id, name)) toast(t().remote.renamed(name), "ok");
    else input.value = d.name;
  }

  async function remove(d: RemoteDevice) {
    confirming = null;
    const name = d.paired ? deviceName(d) : t().remote.pendingName;
    if (await revokeDevice(d.id)) toast(t().remote.removed(name), "ok");
  }

  function open(url: string) {
    openUrl(url).catch(fail);
  }
</script>

<div class="remote">
  <p class="intro">{t().remote.intro}</p>

  <div class="power">
    <button
      class="switch"
      role="switch"
      aria-checked={enabled}
      aria-label={t().remote.switchLabel}
      disabled={remote.busy}
      onclick={toggle}><span class="knob"></span></button
    >
    <div class="who">
      <b>{t().remote.switchLabel}</b>
      <span class="sub" class:ok={line.kind === "ok"} class:err={line.kind === "err"}>{line.text}</span>
      {#if status?.running}
        <span class="hosts">
          {#each status.hosts as h (h)}
            <span>{h}{#if isTailscale(h)}<i>Tailscale</i>{/if}</span>
          {:else}
            <span>{t().remote.noNetwork}</span>
          {/each}
        </span>
      {/if}
    </div>
    <span class="spacer"></span>
    <label class="port" title={t().remote.portTitle}>
      {t().remote.port}
      <input
        type="text"
        inputmode="numeric"
        maxlength="5"
        bind:value={portText}
        onchange={savePort}
        onkeydown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  </div>

  <div class="label">{t().remote.connect}</div>
  {#if pairState === "qr" && pair}
    <div class="pair">
      <div class="qr" role="img" aria-label={t().remote.link}>{@html pair.qrSvg}</div>
      <div class="pair-side">
        <ol class="steps">
          {#each t().remote.steps as s, i (i)}
            <li><span class="step-n">{i + 1}</span><span>{@html s}</span></li>
          {/each}
        </ol>
        <div class="link">
          <input
            type="text"
            readonly
            value={pair.url}
            aria-label={t().remote.link}
            onfocus={(e) => (e.target as HTMLInputElement).select()}
          />
          <button onclick={copyLink}><Icon name="copy" size={13} /> {t().remote.copy}</button>
        </div>
        <p class="hint">{t().remote.linkHint}</p>
        <div class="row">
          <span class="countdown"><Icon name="clock" size={12} /> {t().remote.validFor(fmtCountdown(pair.expiresAt - now))}</span>
          <span class="spacer"></span>
          <button class="ghost small" onclick={closePair}>{t().common.cancel}</button>
        </div>
      </div>
    </div>
  {:else if pairState === "done" && pairDev}
    <div class="paired">
      <span class="ok-mark"><Icon name="check" size={16} /></span>
      <div class="who">
        <b>{t().remote.pairedTitle(deviceName(pairDev))}</b>
        <span class="sub">{t().remote.pairedText}</span>
      </div>
      <span class="spacer"></span>
      <button class="ghost" disabled={remote.busy} onclick={pairPhone}>{t().remote.another}</button>
      <button class="primary" onclick={() => (remote.pair = null)}>{t().remote.done}</button>
    </div>
  {:else}
    <div class="connect">
      <button class="primary" disabled={remote.busy} onclick={pairPhone}>
        <Icon name="phone" size={13} />
        {pairState === "expired" ? t().remote.newQr : t().remote.connect}
      </button>
      <span class="sub">{pairState === "expired" ? t().remote.expired : t().remote.connectHint}</span>
    </div>
  {/if}

  <div class="label">{t().remote.devices} <span class="n">{pairedCount}</span></div>
  <div class="list">
    {#each devices as d (d.id)}
      <div class="dev">
        <span class="dot" class:ok={d.connected} class:pending={!d.paired}></span>
        <div class="who">
          {#if d.paired}
            <input
              type="text"
              class="name-input"
              value={d.name}
              placeholder={t().remote.unnamed}
              aria-label={t().remote.nameLabel}
              title={t().remote.renameTitle}
              onchange={(e) => rename(d, e.target as HTMLInputElement)}
            />
          {:else}
            <span class="pending-name">{t().remote.pendingName}</span>
          {/if}
          <span class="sub" class:live={d.connected}>{seen(d)}</span>
        </div>
        <span class="spacer"></span>
        {#if confirming === d.id}
          <span class="confirm">{t().remote.confirmRemove}</span>
          <button class="small danger" onclick={() => remove(d)}>{t().remote.removeYes}</button>
          <button class="ghost small" onclick={() => (confirming = null)}>{t().common.cancel}</button>
        {:else}
          {#if d.client}<span class="badge">{t().remote.client[d.client] ?? d.client}</span>{/if}
          <button class="ghost icon del" title={t().remote.remove} aria-label={t().remote.remove} onclick={() => (confirming = d.id)}>
            <Icon name="trash" size={14} />
          </button>
        {/if}
      </div>
    {:else}
      <p class="empty">{t().remote.none}</p>
    {/each}
  </div>

  <p class="note"><Icon name="alert" size={13} /><span>{@html t().remote.warning}</span></p>
  <p class="apps">
    <span class="muted">{t().remote.apps}</span>
    <button class="ext" onclick={() => open(APK)}><Icon name="download" size={12} />{t().remote.apk}</button>
    <button class="ext" onclick={() => open(IPA)}><Icon name="download" size={12} />{t().remote.ipa}</button>
    <button class="ext" onclick={() => open(t().remote.docsUrl)}>{t().remote.guide}</button>
  </p>
</div>

<style>
  .remote {
    display: flex;
    flex-direction: column;
  }
  .intro {
    margin: 0 0 16px;
    font-size: 12.5px;
    line-height: 1.6;
    color: var(--fg-2);
    max-width: 70ch;
  }
  .label {
    margin: 22px 0 8px;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .label .n {
    color: var(--fg-2);
    letter-spacing: 0;
  }
  .who {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .who b {
    font-weight: 600;
  }
  .sub {
    font-size: 11.5px;
    color: var(--muted);
    line-height: 1.45;
  }
  .sub.ok,
  .sub.live {
    color: var(--ok);
  }
  .sub.err {
    color: var(--err);
  }

  /* ------------------------------------------------------------ on/off */
  .power {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 14px;
    background: var(--bg-2);
    border-radius: var(--radius);
  }
  .switch {
    position: relative;
    flex: none;
    width: 34px;
    min-width: 34px;
    height: 20px;
    min-height: 20px;
    padding: 0;
    border-radius: 10px;
    background: var(--line-2);
  }
  .switch:hover:not(:disabled) {
    background: var(--line-3);
  }
  .switch .knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--fg-2);
    transition: transform 0.16s cubic-bezier(0.4, 0, 0.2, 1);
  }
  .switch[aria-checked="true"],
  .switch[aria-checked="true"]:hover:not(:disabled) {
    background: var(--accent);
  }
  .switch[aria-checked="true"] .knob {
    transform: translateX(14px);
    background: var(--accent-ink);
  }
  .hosts {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    font: 400 11px/1.5 var(--mono);
    color: var(--fg-2);
  }
  .hosts i {
    font-style: normal;
    color: var(--muted);
    margin-left: 6px;
  }
  .port {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--muted);
  }
  .port input {
    width: 70px;
    font: 400 12px/1.2 var(--mono);
    background: var(--bg-3);
    text-align: center;
  }

  /* ------------------------------------------------------------ pairing */
  .connect {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .connect button {
    min-height: 30px;
  }
  .pair {
    display: flex;
    gap: 22px;
    padding: 16px;
    background: var(--bg-2);
    border-radius: var(--radius);
  }
  .qr {
    flex: none;
    width: 212px;
    height: 212px;
    padding: 14px;
    background: #fff;
    border-radius: var(--radius);
  }
  .qr :global(svg) {
    display: block;
    width: 100%;
    height: 100%;
  }
  .pair-side {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .steps li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--fg-2);
  }
  .steps li :global(b) {
    color: var(--fg);
    font-weight: 600;
  }
  .steps .step-n {
    margin-top: 1px;
  }
  .link {
    display: flex;
    gap: 8px;
    margin-top: 2px;
  }
  .link input {
    flex: 1;
    min-width: 0;
    font: 400 11.5px/1.2 var(--mono);
    color: var(--fg-2);
    background: var(--bg-3);
    text-overflow: ellipsis;
  }
  .link button {
    min-height: 28px;
    background: var(--bg-3);
  }
  .link button:hover:not(:disabled) {
    background: var(--line-2);
  }
  .hint {
    margin: -4px 0 0;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--muted);
  }
  .countdown {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font: 400 11.5px/1 var(--mono);
    color: var(--fg-2);
  }
  .pair-side .row {
    margin-top: auto;
  }
  .paired {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px;
    background: var(--bg-2);
    border-radius: var(--radius);
  }
  .paired button {
    min-height: 30px;
  }
  .ok-mark {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    background: rgba(111, 201, 139, 0.14);
    color: var(--ok);
  }

  /* ------------------------------------------------------------ devices */
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .dev {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 52px;
    padding: 8px 8px 8px 14px;
    background: var(--bg-2);
    border-radius: var(--radius);
  }
  .dot.pending {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px var(--line-3);
  }
  .dev .name-input {
    width: 260px;
    font-weight: 600;
    padding: 2px 6px;
    margin-left: -6px;
    background: transparent;
    border-color: transparent;
  }
  .dev .name-input:hover,
  .dev .name-input:focus {
    border-color: var(--line-3);
  }
  .pending-name {
    font-weight: 600;
    color: var(--fg-2);
  }
  .confirm {
    font-size: 12px;
    color: var(--fg-2);
  }
  .dev button.danger {
    background: var(--bg-3);
  }
  .del:hover:not(:disabled) {
    color: var(--err);
  }
  .empty {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }

  /* ------------------------------------------------------------ notes */
  .note {
    display: flex;
    gap: 10px;
    margin: 18px 0 0;
    padding: 10px 14px;
    border-radius: var(--radius);
    background: var(--warn-soft);
    font-size: 12px;
    line-height: 1.55;
    color: var(--fg-2);
  }
  .note :global(.ic) {
    margin-top: 2px;
    color: var(--warn);
  }
  .note :global(b) {
    color: var(--fg);
    font-weight: 600;
  }
  .apps {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 14px;
    margin: 12px 0 0;
    font-size: 12px;
  }
  .ext {
    min-height: 0;
    padding: 0;
    gap: 5px;
    background: none;
    color: var(--fg);
    text-decoration: underline;
    text-decoration-color: var(--line-3);
    text-underline-offset: 3px;
  }
  .ext:hover:not(:disabled) {
    background: none;
    text-decoration-color: var(--fg-2);
  }
</style>
