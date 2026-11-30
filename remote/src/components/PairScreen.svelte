<script lang="ts">
  import Header from "./Header.svelte";
  import Icon from "./Icon.svelte";
  import { app, back, pairWith, showPaired } from "../lib/store.svelte";
  import { isTauri } from "../lib/transport";
  import { isIOS, isMobile } from "../lib/device";
  import { t } from "../lib/i18n/index.svelte";

  let link = $state("");
  let error = $state("");
  let scanning = $state(false);
  let cameraDenied = $state(false);

  // the native app scans with the camera; a web page relies on the phone's camera app
  const canScan = isTauri && isMobile;
  // plain-HTTP LAN pages have no clipboard API: then the field takes a long-press paste
  const canPaste = typeof navigator !== "undefined" && !!navigator.clipboard?.readText;

  function connect(text = link) {
    error = "";
    const dev = pairWith(text);
    if (!dev) {
      error = t().pair.invalid;
      return;
    }
    link = "";
    showPaired(dev);
  }

  async function paste() {
    try {
      const text = await navigator.clipboard.readText();
      link = text.trim();
      if (link) connect(link);
    } catch {
      (document.getElementById("pair-link") as HTMLInputElement | null)?.focus();
    }
  }

  async function scan() {
    error = "";
    cameraDenied = false;
    const bs = await import("@tauri-apps/plugin-barcode-scanner");
    try {
      let perm = await bs.checkPermissions();
      if (perm !== "granted") perm = await bs.requestPermissions();
      if (perm !== "granted") {
        cameraDenied = true;
        return;
      }
      scanning = true;
      document.documentElement.classList.add("scanning");
      const r = await bs.scan({ windowed: true, formats: [bs.Format.QRCode] });
      connect(r.content);
    } catch {
      // cancelled
    } finally {
      scanning = false;
      document.documentElement.classList.remove("scanning");
    }
  }

  async function cancelScan() {
    const bs = await import("@tauri-apps/plugin-barcode-scanner");
    bs.cancel().catch(() => {});
  }

  async function openSettings() {
    const bs = await import("@tauri-apps/plugin-barcode-scanner");
    bs.openAppSettings().catch(() => {});
  }
</script>

{#if scanning}
  <!-- the camera shows through the transparent webview -->
  <div class="scanner">
    <p>{t().pair.scanning}</p>
    <div class="frame"></div>
    <button class="primary" onclick={cancelScan}>{t().common.cancel}</button>
  </div>
{:else}
  <div class="screen">
    <Header title={t().pair.title} brand onback={app.computers.length ? back : undefined} />
    <div class="scroll">
      <p class="lead">{t().pair.lead}</p>

      <section>
        <h2 class="label bolt">{t().pair.howTitle}</h2>
        <ol>
          {#each t().pair.steps as step, i (i)}
            <li><span class="step-n">{i + 1}</span><span>{step}</span></li>
          {/each}
        </ol>

        {#if canScan}
          <button class="primary wide big" onclick={scan}><Icon name="scan" size={20} />{t().pair.scan}</button>
          {#if cameraDenied}
            <p class="note warn">{t().pair.cameraDenied} <button class="link" onclick={openSettings}>{t().pair.openSettings}</button></p>
          {/if}
        {:else if !isTauri}
          <p class="note">{t().pair.webScanHint}</p>
        {/if}

        <form
          class="paste"
          onsubmit={(e) => {
            e.preventDefault();
            connect();
          }}
        >
          <label for="pair-link" class="field-label">{t().pair.pasteLabel}</label>
          <div class="field">
            <input
              id="pair-link"
              type="url"
              inputmode="url"
              autocomplete="off"
              autocapitalize="off"
              spellcheck="false"
              placeholder={t().pair.pastePlaceholder}
              bind:value={link}
              oninput={() => (error = "")}
            />
            {#if canPaste && !link}
              <button type="button" class="small paste-btn" onclick={paste}><Icon name="paste" size={16} />{t().pair.paste}</button>
            {/if}
          </div>
          {#if error}<p class="note err" role="alert">{error}</p>{/if}
          <button type="submit" class="wide" class:primary={!canScan} disabled={!link.trim()}>{t().pair.connect}</button>
        </form>
        {#if isIOS && !isTauri}
          <p class="note">{t().pair.homeScreenHint}</p>
        {/if}
      </section>

      <dl>
        <div>
          <dt><Icon name="wifi" size={16} />{t().pair.networkTitle}</dt>
          <dd>{t().pair.network}</dd>
        </div>
        <div>
          <dt><Icon name="lock" size={16} />{t().pair.securityTitle}</dt>
          <dd>{t().pair.security}</dd>
        </div>
      </dl>
    </div>
  </div>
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
    padding: 8px calc(20px + var(--safe-r)) calc(28px + var(--safe-b)) calc(20px + var(--safe-l));
  }
  .scroll > * {
    max-width: 560px;
    margin-left: auto;
    margin-right: auto;
  }
  .lead {
    margin: 6px auto 26px;
    font-size: 17px;
    line-height: 1.45;
    color: var(--fg);
  }
  h2 {
    margin: 0 0 14px;
    font-weight: 500;
  }
  ol {
    list-style: none;
    margin: 0 0 20px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  li {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    color: var(--fg-2);
    line-height: 1.45;
  }
  li .step-n {
    margin-top: 0;
  }
  .big {
    min-height: 50px;
    font-size: 16px;
  }
  .paste {
    margin-top: 18px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .field-label {
    font-size: 13px;
    color: var(--muted);
  }
  .field {
    position: relative;
  }
  .field input {
    font-family: var(--mono);
    font-size: 16px;
    min-height: 48px;
    padding-right: 96px;
  }
  .paste-btn {
    position: absolute;
    right: 6px;
    top: 50%;
    transform: translateY(-50%);
    background: var(--bg-3);
    gap: 6px;
  }
  .paste button[type="submit"] {
    min-height: 46px;
  }
  .note {
    margin: 12px 0 0;
    font-size: 13.5px;
    color: var(--muted);
    line-height: 1.45;
  }
  .note.warn {
    color: var(--warn);
  }
  .note.err {
    margin: 0;
    color: var(--err);
  }
  dl {
    margin: 30px auto 0;
  }
  dl > div {
    padding: 14px 0;
    border-top: 1px solid var(--line);
  }
  dt {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
    font-size: 14.5px;
  }
  dt :global(svg) {
    color: var(--fg-2);
  }
  dd {
    margin: 4px 0 0 24px;
    color: var(--muted);
    font-size: 14px;
    line-height: 1.5;
  }
  .scanner {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    padding: calc(24px + var(--safe-t)) 24px calc(28px + var(--safe-b));
    background: transparent;
  }
  .scanner p {
    margin: 0;
    padding: 10px 14px;
    border-radius: var(--radius);
    background: rgba(15, 15, 14, 0.8);
    text-align: center;
  }
  .frame {
    width: min(70vw, 300px);
    aspect-ratio: 1;
    border-radius: var(--radius-lg);
    box-shadow: 0 0 0 2px var(--accent), 0 0 0 100vmax rgba(15, 15, 14, 0.45);
  }
  .scanner button {
    min-width: 160px;
    min-height: 48px;
  }
</style>
