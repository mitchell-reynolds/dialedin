<script lang="ts">
  import { rpc } from "../lib/backend";
  import { app, go, sourceOf } from "../lib/store.svelte";
  import type { SearchResults } from "../lib/types";
  import Icon from "./Icon.svelte";
  import Tile from "./Tile.svelte";
  import TrackList from "./TrackList.svelte";

  let q = $state("");
  let results = $state<SearchResults | null>(null);
  let failed = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let input: HTMLInputElement | undefined = $state();

  $effect(() => {
    input?.focus();
  });

  function onInput() {
    clearTimeout(timer);
    const query = q.trim();
    if (!query) {
      results = null;
      failed = null;
      return;
    }
    timer = setTimeout(async () => {
      const mine = ++seq;
      try {
        const r = await rpc<SearchResults>("catalog.search", { q: query });
        if (mine === seq) {
          results = r;
          failed = null;
        }
      } catch (e) {
        if (mine === seq) failed = (e as Error).message;
      }
    }, 280);
  }

  const none = $derived(
    !!results && results.tracks.length + results.albums.length + results.artists.length + results.playlists.length === 0,
  );
</script>

<div class="sp">
  <div class="sp-pad">
    <label class="box">
      <Icon name="search" />
      <input bind:this={input} bind:value={q} oninput={onInput} placeholder="Playlists, albums, artists, songs" aria-label="Search Spotify" spellcheck="false" />
      {#if q}<button class="icon-btn" onclick={() => { q = ""; onInput(); input?.focus(); }} aria-label="Clear"><Icon name="x" size={16} /></button>{/if}
    </label>

    {#if failed}
      <p class="muted msg">{failed}</p>
    {:else if !results}
      <p class="muted msg">Search all of Spotify. {app.picking ? "Songs cannot be a block's music, so pick a playlist, album or artist." : "Double-click a song to play it."}</p>
    {:else if none}
      <p class="muted msg">Nothing found for "{q.trim()}".</p>
    {:else}
      {#if results.playlists.length}
        <h2 class="sp-section">Playlists</h2>
        <div class="grid">
          {#each results.playlists as p (p.id)}<Tile source={sourceOf.playlist(p)} onopen={() => go({ name: "playlist", id: p.id })} />{/each}
        </div>
      {/if}
      {#if results.albums.length}
        <h2 class="sp-section">Albums</h2>
        <div class="grid">
          {#each results.albums as a (a.id)}<Tile source={sourceOf.album(a)} onopen={() => go({ name: "album", id: a.id })} />{/each}
        </div>
      {/if}
      {#if results.artists.length}
        <h2 class="sp-section">Artists</h2>
        <div class="grid">
          {#each results.artists as a (a.id)}<Tile source={sourceOf.artist(a)} onopen={() => go({ name: "artist", id: a.id })} />{/each}
        </div>
      {/if}
      {#if results.tracks.length && !app.picking}
        <h2 class="sp-section">Songs</h2>
        <TrackList tracks={results.tracks} />
      {/if}
    {/if}
  </div>
</div>

<style>
  .box {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 44px;
    padding: 0 8px 0 14px;
    border-radius: 999px;
    background: var(--sp-ctrl);
    color: var(--sp-sub);
    max-width: 480px;
  }
  .box:focus-within {
    outline: 2px solid #fff;
    color: #fff;
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    background: none;
    border: 0;
    outline: none;
    color: #fff;
    font-size: 14px;
    user-select: text;
    -webkit-user-select: text;
  }
  input::placeholder {
    color: var(--sp-sub);
  }
  .msg {
    margin-top: 22px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 30px 24px;
  }
</style>
