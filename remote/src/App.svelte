<script lang="ts">
  import { onMount } from "svelte";
  import PairScreen from "./components/PairScreen.svelte";
  import ComputersScreen from "./components/ComputersScreen.svelte";
  import ThreadsScreen from "./components/ThreadsScreen.svelte";
  import ThreadScreen from "./components/ThreadScreen.svelte";
  import Toasts from "./components/Toasts.svelte";
  import { app } from "./lib/store.svelte";

  // Follow the visual viewport, so the input row stays above the on-screen
  // keyboard also where the browser doesn't resize the page for it (iOS).
  onMount(() => {
    const vv = window.visualViewport;
    if (!vv) return;
    const root = document.documentElement.style;
    const update = () => {
      root.setProperty("--vv-h", `${vv.height}px`);
      root.setProperty("--vv-top", `${vv.offsetTop}px`);
      // with the keyboard up, the home-indicator inset sits under the keyboard
      const keyboard = window.innerHeight - vv.height > 120;
      root.setProperty("--kb-safe-b", keyboard ? "0px" : "env(safe-area-inset-bottom, 0px)");
      if (vv.offsetTop === 0 && window.scrollY) window.scrollTo(0, 0);
    };
    vv.addEventListener("resize", update);
    vv.addEventListener("scroll", update);
    update();
    return () => {
      vv.removeEventListener("resize", update);
      vv.removeEventListener("scroll", update);
    };
  });
</script>

<div class="shell">
  {#if app.view.screen === "pair"}
    <PairScreen />
  {:else if app.view.screen === "computers"}
    <ComputersScreen />
  {:else if app.view.screen === "threads"}
    {#key app.view.dev}
      <ThreadsScreen dev={app.view.dev} />
    {/key}
  {:else}
    {#key `${app.view.dev}/${app.view.th}`}
      <ThreadScreen dev={app.view.dev} th={app.view.th} />
    {/key}
  {/if}
  <Toasts />
</div>

<style>
  .shell {
    position: fixed;
    left: 0;
    right: 0;
    top: var(--vv-top, 0px);
    height: var(--vv-h, 100%);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg);
  }
  :global(html.scanning) .shell {
    background: transparent;
  }
</style>
