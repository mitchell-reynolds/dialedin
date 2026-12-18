<script lang="ts">
  import { onMount } from "svelte";
  import { carrying } from "./lib/carry.svelte";
  import { app, call, init, playback, togglePlay } from "./lib/store.svelte";
  import Collection from "./components/Collection.svelte";
  import Connect from "./components/Connect.svelte";
  import HowItWorks from "./components/HowItWorks.svelte";
  import Menu from "./components/Menu.svelte";
  import PickBar from "./components/PickBar.svelte";
  import PlayerBar from "./components/PlayerBar.svelte";
  import PomoEditor from "./components/PomoEditor.svelte";
  import SchedulePage from "./components/SchedulePage.svelte";
  import Session from "./components/Session.svelte";
  import SettingsPage from "./components/SettingsPage.svelte";
  import Shelf from "./components/Shelf.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import Spotify from "./components/Spotify.svelte";
  import Toasts from "./components/Toasts.svelte";
  import { startZoom } from "./lib/zoom";

  onMount(() => {
    startZoom();
    void init();
  });

  const connected = $derived(app.status?.connection === "connected");
  const route = $derived(app.route);
  const notice = $derived(app.snap?.notice ?? null);

  function onKey(e: KeyboardEvent) {
    const el = e.target as HTMLElement | null;
    const typing = !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable);
    if (e.code === "Space" && !typing && connected && !(el instanceof HTMLButtonElement)) {
      e.preventDefault();
      if (!e.repeat && playback()) void togglePlay();
    }
  }

  // The second click of a double click goes to the button the first one was
  // on. A click that put another button under the pointer did not ask for
  // that one too.
  let clicked: Element | null = null;
  function oneClick(e: MouseEvent) {
    const button = (e.target as Element | null)?.closest?.("button") ?? null;
    if (e.detail < 2) clicked = button;
    else if (button !== clicked) {
      e.stopPropagation();
      e.preventDefault();
    }
  }
</script>

<svelte:window onkeydown={onKey} onclickcapture={oneClick} />

{#if !app.ready || app.status?.connection === "restoring"}
  <div class="boot"></div>
{:else if app.offline}
  <div class="boot">
    <p>dialedin's engine did not start. Quit and open dialedin again.</p>
  </div>
{:else if !connected}
  <Connect />
{:else}
  <div class="shell">
    <Sidebar />
    <main>
      <PickBar />
      {#if notice}
        <div class="notice">
          <span>{notice.message}</span>
          {#if notice.code === "no_device"}
            <button class="btn" onclick={() => call("spotify.launch")}>Open Spotify</button>
          {:else if notice.code === "unauthorized"}
            <button class="btn" onclick={() => call("auth.logout")}>Sign in again</button>
          {/if}
        </div>
      {/if}
      <div class="view">
        {#if route.name === "editor" && app.editor}
          <PomoEditor />
        {:else if route.name === "schedule"}
          {#key route.id}<SchedulePage id={route.id} />{/key}
        {:else if route.name === "schedules" || route.name === "pomos"}
          <Shelf kind={route.name} />
        {:else if route.name === "spotify"}
          <Spotify />
        {:else if route.name === "liked"}
          <Collection kind="liked" />
        {:else if route.name === "playlist"}
          {#key route.id}<Collection kind="playlist" id={route.id} />{/key}
        {:else if route.name === "album"}
          {#key route.id}<Collection kind="album" id={route.id} />{/key}
        {:else if route.name === "artist"}
          {#key route.id}<Collection kind="artist" id={route.id} />{/key}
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
<Menu />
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
