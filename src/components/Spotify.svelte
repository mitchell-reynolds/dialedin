<script lang="ts">
  import { onDestroy } from "svelte";
  import { rpc } from "../lib/backend";
  import { app, go, sourceOf, toast } from "../lib/store.svelte";
  import type { AlbumSummary, ArtistSummary, Page, PlaylistSummary, Route, SearchResults, Source, Track } from "../lib/types";
  import Icon from "./Icon.svelte";
  import Tile from "./Tile.svelte";
  import TrackList from "./TrackList.svelte";

  interface Item {
    source: Source;
    route: Route;
  }
  const playlistItem = (p: PlaylistSummary): Item => ({ source: sourceOf.playlist(p), route: { name: "playlist", id: p.id } });
  const albumItem = (a: AlbumSummary): Item => ({ source: sourceOf.album(a), route: { name: "album", id: a.id } });
  const artistItem = (a: ArtistSummary): Item => ({ source: sourceOf.artist(a), route: { name: "artist", id: a.id } });

  let gone = false;
  onDestroy(() => (gone = true));

  // ---- The person's own library ----

  type Tab = "playlists" | "albums" | "artists";
  const tabs: { id: Tab; label: string; none: string }[] = [
    { id: "playlists", label: "Playlists", none: "No playlists yet." },
    { id: "albums", label: "Albums", none: "No saved albums yet." },
    { id: "artists", label: "Artists", none: "You are not following any artists yet." },
  ];
  const shelf = () => ({ items: [] as Item[], next: null as string | null, loading: false, complete: false });
  const shelves = $state({ playlists: shelf(), albums: shelf(), artists: shelf() });
  let tab = $state<Tab>("playlists");
  let likedTotal = $state<number | null>(null);
  const current = $derived(shelves[tab]);

  async function page(which: Tab, next: string | null): Promise<{ items: Item[]; next?: string | null }> {
    if (which === "artists") {
      const p = await rpc<Page<ArtistSummary>>("library.artists", { after: next });
      return { items: p.items.map(artistItem), next: p.next };
    }
    const offset = Number(next ?? 0);
    if (which === "albums") {
      const p = await rpc<Page<AlbumSummary>>("library.albums", { offset });
      return { items: p.items.map(albumItem), next: p.next };
    }
    const p = await rpc<Page<PlaylistSummary>>("library.playlists", { offset });
    return { items: p.items.map(playlistItem), next: p.next };
  }

  /** Load a shelf to the end, page by page, carrying on where it stopped. */
  async function load(which: Tab) {
    const s = shelves[which];
    if (s.loading || s.complete) return;
    s.loading = true;
    try {
      while (!s.complete && !gone) {
        const p = await page(which, s.next);
        s.items.push(...p.items);
        s.next = p.next ?? null;
        s.complete = !s.next;
      }
    } catch (e) {
      if (!gone) toast("error", (e as Error).message);
    }
    s.loading = false;
  }

  function open(which: Tab) {
    tab = which;
    void load(which);
  }

  open("playlists");
  rpc<Page<Track>>("library.liked", { offset: 0 })
    .then((l) => (likedTotal = l.total))
    .catch(() => {});

  // ---- Search ----

  let q = $state("");
  let results = $state<SearchResults | null>(null);
  let failed = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let input: HTMLInputElement | undefined = $state();

  function onInput() {
    clearTimeout(timer);
    const mine = ++seq;
    const query = q.trim();
    if (!query) {
      results = null;
      failed = null;
      return;
    }
    timer = setTimeout(async () => {
      try {
        const r = await rpc<SearchResults>("catalog.search", { q: query });
        if (mine !== seq) return;
        results = r;
        failed = null;
      } catch (e) {
        if (mine === seq) failed = (e as Error).message;
      }
    }, 280);
  }

  function clear() {
    q = "";
    onInput();
    input?.focus();
  }

  const found = $derived(
    results
      ? [
          { title: "Playlists", items: results.playlists.map(playlistItem) },
          { title: "Albums", items: results.albums.map(albumItem) },
          { title: "Artists", items: results.artists.map(artistItem) },
        ].filter((g) => g.items.length > 0)
      : [],
  );
  // A song cannot be a block's music, so songs are left out while picking.
  const songs = $derived(app.picking ? [] : (results?.tracks ?? []));
</script>

<div class="sp">
  <div class="sp-pad">
    <label class="box">
      <Icon name="search" />
      <input bind:this={input} bind:value={q} oninput={onInput} placeholder="Playlists, albums, artists, songs" aria-label="Search Spotify" spellcheck="false" />
      {#if q}<button class="icon-btn" onclick={clear} aria-label="Clear"><Icon name="x" size={16} /></button>{/if}
    </label>

    {#if failed}
      <p class="muted msg">{failed}</p>
    {:else if results}
      {#each found as g}
        <h2 class="sp-section">{g.title}</h2>
        <div class="grid">
          {#each g.items as t}<Tile source={t.source} onopen={() => go(t.route)} />{/each}
        </div>
      {/each}
      {#if songs.length}
        <h2 class="sp-section">Songs</h2>
        <TrackList tracks={songs} />
      {:else if found.length === 0}
        <p class="muted msg">Nothing found.</p>
      {/if}
    {:else}
      <div class="tabs" role="tablist">
        {#each tabs as t}
          <button class="pill" class:light={tab === t.id} role="tab" aria-selected={tab === t.id} onclick={() => open(t.id)}>{t.label}</button>
        {/each}
      </div>
      <div class="grid">
        {#if tab === "playlists"}
          <Tile source={sourceOf.liked(likedTotal)} onopen={() => go({ name: "liked" })} />
        {/if}
        {#each current.items as t}<Tile source={t.source} onopen={() => go(t.route)} />{/each}
      </div>
      {#if current.loading}
        <p class="muted msg">Loading</p>
      {:else if !current.complete}
        <button class="pill msg" onclick={() => load(tab)}>Load the rest</button>
      {:else if current.items.length === 0}
        <p class="muted msg">{tabs.find((t) => t.id === tab)?.none}</p>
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
  .tabs {
    display: flex;
    gap: 8px;
    margin: 22px 0 28px;
  }
  /* Tabs use Spotify's pill style, so opt out of the app-wide selection look. */
  .tabs .pill {
    outline: none;
  }
  .tabs .pill.light {
    background: #fff;
  }
  .msg {
    margin-top: 28px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 30px 24px;
  }
</style>
