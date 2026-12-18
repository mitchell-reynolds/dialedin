<script lang="ts">
  import { rpc } from "../lib/backend";
  import { app, back, choose, go, play, sourceOf } from "../lib/store.svelte";
  import type { AlbumSummary, ArtistSummary, Page, PlaylistSummary, Source, Track } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Tile from "./Tile.svelte";
  import TrackList from "./TrackList.svelte";

  // One page for the things a block can play: a playlist, an album, an artist,
  // or Liked Songs.
  let { kind, id = "" }: { kind: "playlist" | "album" | "artist" | "liked"; id?: string } = $props();

  let source = $state<Source | null>(null);
  let detail = $state("");
  let tracks = $state<Page<Track> | null>(null);
  let albums = $state<AlbumSummary[]>([]);
  let unreadable = $state(false);
  let error = $state<string | null>(null);
  let loading = $state(true);

  $effect(() => {
    const k = kind;
    const i = id;
    let stale = false;
    loading = true;
    error = null;
    source = null;
    tracks = null;
    albums = [];
    unreadable = false;
    (async () => {
      try {
        if (k === "playlist") {
          const r = await rpc<{ playlist: PlaylistSummary; tracks: Page<Track> | null }>("catalog.playlist", { id: i });
          if (stale) return;
          source = sourceOf.playlist(r.playlist);
          detail = [r.playlist.owner_name ? `By ${r.playlist.owner_name}` : "", r.playlist.total != null ? `${r.playlist.total} songs` : ""].filter(Boolean).join(", ");
          tracks = r.tracks;
          unreadable = r.tracks == null;
        } else if (k === "album") {
          const r = await rpc<{ album: AlbumSummary; tracks: Page<Track> }>("catalog.album", { id: i });
          if (stale) return;
          source = sourceOf.album(r.album);
          detail = [r.album.artists.map((a) => a.name).join(", "), r.album.year ?? "", r.album.total != null ? `${r.album.total} songs` : ""].filter(Boolean).join(", ");
          tracks = r.tracks;
        } else if (k === "artist") {
          const r = await rpc<{ artist: ArtistSummary; albums: Page<AlbumSummary> }>("catalog.artist", { id: i });
          if (stale) return;
          source = sourceOf.artist(r.artist);
          detail = "Artist";
          albums = r.albums.items;
        } else {
          const r = await rpc<Page<Track>>("library.liked", { offset: 0 });
          if (stale) return;
          source = sourceOf.liked(r.total);
          detail = `${r.total} songs`;
          tracks = r;
        }
      } catch (e) {
        if (stale) return;
        // Spotify tells apps nothing about its own playlists. One added by its link still has its name, and plays.
        const linked = k === "playlist" && app.music.find((m) => m.uri === `spotify:playlist:${i}`);
        if (linked) {
          source = linked;
          detail = "Playlist";
          unreadable = true;
        } else {
          error = (e as Error).message;
        }
      }
      if (!stale) loading = false;
    })();
    return () => (stale = true);
  });

  async function more() {
    const shown = tracks;
    if (!shown?.next) return;
    const offset = Number(shown.next);
    const page =
      kind === "playlist"
        ? await rpc<Page<Track>>("catalog.playlist_tracks", { id, offset })
        : kind === "album"
          ? (await rpc<{ tracks: Page<Track> }>("catalog.album", { id, offset })).tracks
          : await rpc<Page<Track>>("library.liked", { offset });
    // Another page, or the same songs asked for twice, came in meanwhile.
    if (tracks === shown) tracks = { ...page, items: [...shown.items, ...page.items] };
  }
</script>

<div class="sp">
  <div class="sp-pad">
    <button class="icon-btn backbtn" onclick={back} aria-label="Back"><Icon name="left" /></button>
    {#if error}
      <p class="muted">{error}</p>
    {:else if source}
      <header>
        <Cover src={source.image_url} name={source.name} size={168} round={kind === "artist"} icon={kind === "liked" ? "heart" : null} />
        <div class="htext">
          <h1 class="sp-title">{source.name}</h1>
          <p class="muted">{detail}</p>
          <div class="acts">
            {#if app.picking}
              <button class="pill light" onclick={() => choose(source!)}>Use for this {app.picking.side === "focus" ? "Focus" : "Recharge"} Block</button>
              <button class="pill" onclick={() => play(source!)}>Listen first</button>
            {:else}
              <button class="pill light" onclick={() => play(source!)}><Icon name="play" size={15} />Play</button>
            {/if}
          </div>
        </div>
      </header>

      {#if unreadable}
        <p class="note">
          Spotify only shares a playlist's song list with apps when you own the playlist. This one still plays, and it
          works for focus or recharge. dialedin just cannot show its songs here.
        </p>
      {/if}
      {#if tracks}
        <TrackList tracks={tracks.items} {source} covers={kind !== "album"} />
        {#if tracks.next}<button class="pill more" onclick={more}>Show more</button>{/if}
      {/if}
      {#if kind === "artist"}
        {#if albums.length}
          <h2 class="sp-section">Albums and singles</h2>
          <div class="grid">
            {#each albums as a (a.id)}<Tile source={sourceOf.album(a)} onopen={() => go({ name: "album", id: a.id })} />{/each}
          </div>
        {:else if !loading}
          <p class="muted">No albums to show.</p>
        {/if}
      {/if}
    {/if}
  </div>
</div>

<style>
  .backbtn {
    margin: -8px 0 14px -6px;
    color: var(--sp-sub);
  }
  header {
    display: flex;
    align-items: flex-end;
    gap: 24px;
    margin-bottom: 26px;
  }
  .htext {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .acts {
    display: flex;
    gap: 8px;
    margin-top: 10px;
  }
  .note {
    max-width: 70ch;
    padding: 14px 16px;
    border-radius: 8px;
    background: var(--sp-elev);
    color: var(--sp-sub);
    line-height: 1.5;
  }
  .more {
    margin-top: 20px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 30px 24px;
  }
</style>
