<script lang="ts">
  import { onMount } from "svelte";
  import { carrying } from "./lib/carry.svelte";
  import { AUTOMATION_SETTINGS, app, call, init, setDemo, togglePlay } from "./lib/store.svelte";
  import Builder from "./components/Builder.svelte";
  import HowItWorks from "./components/HowItWorks.svelte";
  import Music from "./components/Music.svelte";
  import PickBar from "./components/PickBar.svelte";
  import PlayerBar from "./components/PlayerBar.svelte";
  import PomoEditor from "./components/PomoEditor.svelte";
  import Session from "./components/Session.svelte";
  import SettingsPage from "./components/SettingsPage.svelte";
  import Shelf from "./components/Shelf.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import Toasts from "./components/Toasts.svelte";
  import { startZoom } from "./lib/zoom";

  onMount(() => {
    startZoom();
    void init();
  });

  const route = $derived(app.route);
  const notice = $derived(app.snap?.notice ?? null);

  function onKey(e: KeyboardEvent) {
    const el = e.target as HTMLElement | null;
    const typing = !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable);
    if (e.code === "Space" && !typing && app.ready && !app.offline && !(el instanceof HTMLButtonElement)) {
      e.preventDefault();
      void togglePlay();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if !app.ready}
  <div class="boot"></div>
{:else if app.offline}
  <div class="boot">
    <p>dialedin's engine did not start. Quit and open dialedin again.</p>
  </div>
{:else}
  <div class="shell">
    <Sidebar />
    <main>
      <PickBar />
      {#if notice}
        <div class="notice">
          <span>{notice.message}</span>
          {#if notice.code === "not_running"}
            <button class="btn" onclick={() => call("spotify.launch")}>Open Spotify</button>
          {:else if notice.code === "not_allowed"}
            <button class="btn" onclick={() => call("app.open", { url: AUTOMATION_SETTINGS })}>Open System Settings</button>
          {:else if notice.code === "not_installed" || notice.code === "unsupported"}
            <button class="btn" onclick={() => setDemo(true)}>Try the demo</button>
          {/if}
        </div>
      {/if}
      <div class="view">
        {#if route.name === "editor" && app.editor}
          <PomoEditor />
        {:else if route.name === "schedule" && app.open?.schedule.id === route.id}
          {#key route.id}<Builder setup={app.open} />{/key}
        {:else if route.name === "schedules" || route.name === "pomos"}
          <Shelf kind={route.name} />
        {:else if route.name === "music"}
          <Music />
        {:else if route.name === "settings"}
          <SettingsPage />
        {:else}
          <Session />
        {/if}
      </div>
    </main>
    <PlayerBar />
  </div>
{/if}

{#if app.help}<HowItWorks />{/if}
<Toasts />
{#if carrying.ref}
  <div class="carried" style:translate="{carrying.x + 14}px {carrying.y + 10}px" aria-hidden="true">{carrying.ref.name}</div>
{/if}

<style>
  .boot {
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--ash);
  }
  .shell {
    height: 100%;
    display: grid;
    grid-template-columns: var(--sidebar-w) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr) var(--player-h);
  }
  .shell > :global(footer) {
    grid-column: 1 / 3;
  }
  main {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--panel);
  }
  .view {
    flex: 1;
    min-height: 0;
  }
  .carried {
    position: fixed;
    left: 0;
    top: 0;
    z-index: 60;
    pointer-events: none;
    max-width: 240px;
    padding: 7px 12px;
    border-radius: 8px;
    background: var(--select);
    outline: 1px solid rgba(250, 249, 245, 0.7);
    outline-offset: -1px;
    color: var(--bone);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.5);
  }
  .notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 9px 16px 9px 32px;
    background: #2a1e1c;
    border-bottom: 1px solid rgba(224, 120, 108, 0.5);
    color: #f3c9c3;
    flex: none;
  }
</style>
