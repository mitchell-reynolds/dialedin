<script lang="ts">
  import { rpc } from "../lib/backend";
  import { go, sourceOf, toast } from "../lib/store.svelte";
  import type { AlbumSummary, ArtistSummary, Page, PlaylistSummary, Track } from "../lib/types";
  import Tile from "./Tile.svelte";

  type Tab = "playlists" | "albums" | "artists";
  let tab = $state<Tab>("playlists");
  let playlists = $state<Page<PlaylistSummary> | null>(null);
  let albums = $state<Page<AlbumSummary> | null>(null);
  let artists = $state<Page<ArtistSummary> | null>(null);
  let likedTotal = $state<number | null>(null);
  let loading = $state(false);

  async function load(which: Tab, more = false) {
    loading = true;
    try {
      if (which === "playlists") {
        const page = await rpc<Page<PlaylistSummary>>("library.playlists", { offset: more ? Number(playlists?.next ?? 0) : 0 });
        playlists = more && playlists ? { ...page, items: [...playlists.items, ...page.items] } : page;
        if (likedTotal == null) {
          rpc<Page<Track>>("library.liked", { offset: 0 })
            .then((l) => (likedTotal = l.total))
            .catch(() => {});
        }
      } else if (which === "albums") {
        const page = await rpc<Page<AlbumSummary>>("library.albums", { offset: more ? Number(albums?.next ?? 0) : 0 });
        albums = more && albums ? { ...page, items: [...albums.items, ...page.items] } : page;
      } else {
        const page = await rpc<Page<ArtistSummary>>("library.artists", { after: more ? (artists?.next ?? null) : null });
        artists = more && artists ? { ...page, items: [...artists.items, ...page.items] } : page;
      }
    } catch (e) {
      toast("error", (e as Error).message);
    }
    loading = false;
  }

  $effect(() => {
    const t = tab;
    const have = t === "playlists" ? playlists : t === "albums" ? albums : artists;
    if (!have) void load(t);
  });

  const current = $derived(tab === "playlists" ? playlists : tab === "albums" ? albums : artists);
  const tabs: { id: Tab; label: string }[] = [
    { id: "playlists", label: "Playlists" },
    { id: "albums", label: "Albums" },
    { id: "artists", label: "Artists" },
  ];
</script>

<div class="sp">
  <div class="sp-pad">
    <h1 class="sp-title">Library</h1>
    <div class="tabs" role="tablist">
      {#each tabs as t}
        <button class="pill" class:light={tab === t.id} role="tab" aria-selected={tab === t.id ? "true" : undefined} onclick={() => (tab = t.id)}>{t.label}</button>
      {/each}
    </div>

    <div class="grid">
      {#if tab === "playlists"}
        <Tile source={sourceOf.liked(likedTotal)} onopen={() => go({ name: "liked" })} />
        {#each playlists?.items ?? [] as p (p.id)}
          <Tile source={sourceOf.playlist(p)} onopen={() => go({ name: "playlist", id: p.id })} />
        {/each}
      {:else if tab === "albums"}
        {#each albums?.items ?? [] as a (a.id)}
          <Tile source={sourceOf.album(a)} onopen={() => go({ name: "album", id: a.id })} />
        {/each}
      {:else}
        {#each artists?.items ?? [] as a (a.id)}
          <Tile source={sourceOf.artist(a)} onopen={() => go({ name: "artist", id: a.id })} />
        {/each}
      {/if}
    </div>

    {#if current && current.items.length === 0 && !loading}
      <p class="muted empty">
        {tab === "albums" ? "No saved albums yet." : tab === "artists" ? "You are not following any artists yet." : ""}
      </p>
    {/if}
    {#if current?.next}
      <button class="pill more" disabled={loading} onclick={() => load(tab, true)}>{loading ? "Loading" : "Show more"}</button>
    {/if}
  </div>
</div>

<style>
  .tabs {
    display: flex;
    gap: 8px;
    margin: 18px 0 28px;
  }
  /* Tabs use Spotify's pill style, so opt out of the app-wide selection outline. */
  .tabs .pill {
    outline: none;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 30px 24px;
  }
  .empty {
    margin-top: 8px;
  }
  .more {
    margin-top: 32px;
  }
</style>
