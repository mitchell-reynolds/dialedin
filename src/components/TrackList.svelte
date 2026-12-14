<script lang="ts">
  import { call, go, play, playback, toast } from "../lib/store.svelte";
  import { dur } from "../lib/time";
  import type { Source, Track } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let { tracks, source = null, covers = true }: { tracks: Track[]; source?: Source | null; covers?: boolean } = $props();
  const nowUri = $derived(playback()?.item?.uri ?? null);

  function start(t: Track) {
    if (source) void play(source, t.uri);
    else void queue(t);
  }

  async function queue(t: Track) {
    if ((await call("player.queue", { uri: t.uri })) !== undefined) toast("info", `Queued "${t.name}".`);
  }
</script>

<div class="list" role="list">
  {#each tracks as t, i (t.uri + i)}
    <div class="row" class:playing={t.uri === nowUri} class:off={!t.playable} role="listitem" ondblclick={() => start(t)}>
      <button class="idx num" onclick={() => start(t)} aria-label="Play {t.name}">
        <span class="n">{i + 1}</span><span class="p"><Icon name="play" size={14} /></span>
      </button>
      {#if covers}<Cover src={t.image_url} name={t.album?.name ?? t.name} size={36} />{/if}
      <div class="meta">
        <span class="title truncate">{t.name}</span>
        <span class="artists truncate">
          {#each t.artists as a, k}{#if k > 0}, {/if}<button class="link" onclick={() => a.id && go({ name: "artist", id: a.id })}>{a.name}</button>{/each}
        </span>
      </div>
      <button class="icon-btn q" onclick={() => queue(t)} title="Add to queue" aria-label="Add {t.name} to queue"><Icon name="queue" size={17} /></button>
      <span class="d num">{dur(t.duration_ms)}</span>
    </div>
  {/each}
</div>

<style>
  .list {
    display: flex;
    flex-direction: column;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 52px;
    padding: 0 12px 0 4px;
    border-radius: 6px;
  }
  .row:hover {
    background: rgba(255, 255, 255, 0.07);
  }
  .idx {
    width: 30px;
    text-align: center;
    color: var(--sp-sub);
    flex: none;
    display: grid;
    place-items: center;
  }
  .idx .p {
    display: none;
    color: #fff;
  }
  .row:hover .idx .n {
    display: none;
  }
  .row:hover .idx .p {
    display: block;
  }
  .meta {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .title {
    color: #fff;
  }
  .artists {
    color: var(--sp-sub);
    font-size: 12px;
  }
  .link:hover {
    color: #fff;
    text-decoration: underline;
  }
  .playing .title {
    font-weight: 700;
  }
  .playing .idx .n {
    color: #fff;
    font-weight: 700;
  }
  .q {
    opacity: 0;
  }
  .row:hover .q,
  .q:focus-visible {
    opacity: 1;
  }
  .d {
    color: var(--sp-sub);
    min-width: 40px;
    text-align: right;
    font-size: 12px;
  }
  .off {
    opacity: 0.4;
  }
</style>
