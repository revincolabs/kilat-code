<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n/index.svelte";

  /** Keys a phone keyboard lacks. Pressing one keeps the text field (and its keyboard) focused. */
  let { onkey, disabled = false }: { onkey: (k: string) => void; disabled?: boolean } = $props();

  const keys: { k: string; label: string; wide?: boolean; repeat?: boolean; icon?: "newline" }[] = [
    { k: "\x1b", label: "Esc" },
    { k: "\t", label: "Tab" },
    { k: "\x1b[Z", label: "⇧Tab", wide: true },
    { k: "up", label: "↑", repeat: true },
    { k: "down", label: "↓", repeat: true },
    { k: "left", label: "←", repeat: true },
    { k: "right", label: "→", repeat: true },
    { k: "\x03", label: "Ctrl+C", wide: true },
    { k: "1", label: "1" },
    { k: "2", label: "2" },
    { k: "3", label: "3" },
    { k: "\r", label: "Enter", wide: true },
    { k: "newline", label: "", wide: true, icon: "newline" },
  ];

  let timer: ReturnType<typeof setTimeout> | undefined;
  let iv: ReturnType<typeof setInterval> | undefined;
  let fired = false;

  function down(e: PointerEvent, key: (typeof keys)[number]) {
    e.preventDefault(); // keep the focus (and the keyboard) where it is
    if (disabled) return;
    fired = false;
    if (!key.repeat) return;
    // arrows repeat while held
    fired = true;
    onkey(key.k);
    timer = setTimeout(() => (iv = setInterval(() => onkey(key.k), 70)), 380);
  }

  function up() {
    clearTimeout(timer);
    clearInterval(iv);
  }

  function click(key: (typeof keys)[number]) {
    if (disabled) return;
    if (key.repeat && fired) return;
    onkey(key.k);
  }
</script>

<div class="bar" role="toolbar" aria-label={t().thread.keys}>
  {#each keys as key (key.k)}
    <button
      class:long={key.wide}
      {disabled}
      aria-label={key.icon ? t().thread.newline : key.label}
      onpointerdown={(e) => down(e, key)}
      onpointerup={up}
      onpointercancel={up}
      onpointerleave={up}
      onclick={() => click(key)}
      oncontextmenu={(e) => e.preventDefault()}
    >
      {#if key.icon}<Icon name="newline" size={17} /><span class="nl">{t().thread.newline}</span>{:else}{key.label}{/if}
    </button>
  {/each}
</div>

<style>
  .bar {
    flex: none;
    display: flex;
    gap: 6px;
    overflow-x: auto;
    overscroll-behavior-x: contain;
    scrollbar-width: none;
    padding: 6px calc(8px + var(--safe-r)) 4px calc(8px + var(--safe-l));
    background: var(--bg-1);
  }
  .bar::-webkit-scrollbar {
    display: none;
  }
  button {
    flex: none;
    min-width: 42px;
    min-height: 38px;
    padding: 0 10px;
    font: 500 14px/1 var(--mono);
    background: var(--bg-3);
    border-radius: var(--radius-sm);
    color: var(--fg);
  }
  button:active:not(:disabled) {
    background: var(--bg-4);
  }
  .long {
    padding: 0 12px;
  }
  .nl {
    font-family: var(--sans);
    font-size: 13.5px;
  }
</style>
