<script lang="ts">
  import { onMount } from "svelte";
  import { app, call, init, session, togglePlay } from "./lib/store.svelte";
  import Collection from "./components/Collection.svelte";
  import Connect from "./components/Connect.svelte";
  import HowItWorks from "./components/HowItWorks.svelte";
  import Library from "./components/Library.svelte";
  import PickBar from "./components/PickBar.svelte";
  import PlayerBar from "./components/PlayerBar.svelte";
  import Search from "./components/Search.svelte";
  import SessionView from "./components/SessionView.svelte";
  import SettingsPage from "./components/SettingsPage.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import SplitEditor from "./components/SplitEditor.svelte";
  import StackBuilder from "./components/StackBuilder.svelte";
  import Toasts from "./components/Toasts.svelte";

  onMount(() => {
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
      void togglePlay();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if !app.ready}
  <div class="boot"></div>
{:else if app.offline}
  <div class="boot">
    <p>DialedIn's engine did not start. Quit and open DialedIn again.</p>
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
        {#if route.name === "home"}
          {#if session()}<SessionView />{:else}<StackBuilder />{/if}
        {:else if route.name === "editor" && app.editor}
          <SplitEditor />
        {:else if route.name === "library"}
          <Library />
        {:else if route.name === "search"}
          <Search />
        {:else if route.name === "liked"}
          <Collection kind="liked" />
        {:else if route.name === "playlist"}
          <Collection kind="playlist" id={route.id} />
        {:else if route.name === "album"}
          <Collection kind="album" id={route.id} />
        {:else if route.name === "artist"}
          <Collection kind="artist" id={route.id} />
        {:else if route.name === "settings"}
          <SettingsPage />
        {:else}
          <StackBuilder />
        {/if}
      </div>
    </main>
    <PlayerBar />
  </div>
{/if}

{#if app.help}<HowItWorks />{/if}
<Toasts />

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
