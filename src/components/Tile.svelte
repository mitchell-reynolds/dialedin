<script lang="ts">
  // One playlist, album or artist on the Music page. A click shows it in
  // Spotify. While music is being chosen for a block, a click chooses it.
  import { app, call, choose, play, removeMusic } from "../lib/store.svelte";
  import type { Source } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let { source }: { source: Source } = $props();
  const picking = $derived(app.picking);
  // The demo's music is not on Spotify: there is nothing to show, and nothing to remove.
  const demo = $derived(app.status?.demo ?? false);
  const liked = $derived(source.kind === "liked");
  const what = $derived(picking ? `Use ${source.name}` : demo ? `Play ${source.name}` : `Show ${source.name} in Spotify`);

  function open() {
    if (picking) void choose(source);
    else if (demo) void play(source);
    else void call("music.open", { uri: source.uri });
  }
</script>

<div class="tile">
  <button class="open" onclick={open} title={what}>
    <Cover src={source.image_url} name={source.name} fluid round={source.kind === "artist"} icon={liked ? "heart" : null} />
    <span class="name truncate">{source.name}</span>
    <span class="sub truncate">{source.subtitle ?? (liked ? "Your saved songs" : "")}</span>
  </button>
  {#if picking}
    <button class="act pill light" onclick={() => choose(source)}>Use</button>
  {:else}
    <button class="act round" onclick={() => play(source)} title="Play" aria-label="Play {source.name}"><Icon name="play" size={18} /></button>
    {#if !demo && !liked}
      <button class="remove" onclick={() => removeMusic(source)} title="Remove from dialedin" aria-label="Remove {source.name}"><Icon name="x" size={14} /></button>
    {/if}
  {/if}
</div>

<style>
  .tile {
    position: relative;
    border-radius: 8px;
    padding: 12px;
    margin: -12px;
  }
  .tile:hover {
    background: var(--sp-elev);
  }
  .open {
    display: flex;
    flex-direction: column;
    width: 100%;
    text-align: left;
  }
  .name {
    margin-top: 10px;
    font-weight: 600;
    color: #fff;
    max-width: 100%;
  }
  .sub {
    color: var(--sp-sub);
    font-size: 12px;
    min-height: 1.45em;
    max-width: 100%;
  }
  .act,
  .remove {
    position: absolute;
    opacity: 0;
    transition:
      opacity 0.12s,
      transform 0.12s;
    box-shadow: 0 8px 18px rgba(0, 0, 0, 0.5);
  }
  .act {
    right: 20px;
    top: calc(100% - 118px);
    transform: translateY(4px);
  }
  .act.round {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: #fff;
    color: #000;
    display: grid;
    place-items: center;
  }
  .remove {
    right: 18px;
    top: 18px;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: rgba(0, 0, 0, 0.7);
    color: #fff;
    display: grid;
    place-items: center;
  }
  .remove:hover {
    background: #000;
  }
  .tile:hover .act,
  .tile:hover .remove,
  .act:focus-visible,
  .remove:focus-visible {
    opacity: 1;
    transform: none;
  }
</style>
