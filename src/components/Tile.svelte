<script lang="ts">
  import { app, choose, go, play, routeOf } from "../lib/store.svelte";
  import type { Source } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  // `onremove`: the tile was added by its link, and can be taken off again.
  let { source, onremove }: { source: Source; onremove?: () => void } = $props();
  const picking = $derived(app.picking);
</script>

<div class="tile">
  <button class="open" onclick={() => go(routeOf(source))}>
    <Cover src={source.image_url} name={source.name} fluid round={source.kind === "artist"} icon={source.kind === "liked" ? "heart" : null} />
    <span class="name truncate">{source.name}</span>
    <span class="sub truncate">{source.subtitle ?? ""}</span>
  </button>
  {#if picking}
    <button class="act pill light" onclick={(e) => e.detail < 2 && choose(source)}>Use</button>
  {:else}
    <button class="act round" onclick={(e) => e.detail < 2 && play(source)} aria-label="Play {source.name}"><Icon name="play" size={18} /></button>
    {#if onremove}
      <button class="remove" onclick={onremove} title="Remove from dialedin" aria-label="Remove {source.name}"><Icon name="x" size={14} /></button>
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
  .act.round {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: #fff;
    color: #000;
    display: grid;
    place-items: center;
  }
  .tile:hover .act,
  .tile:hover .remove,
  .act:focus-visible,
  .remove:focus-visible {
    opacity: 1;
    transform: none;
  }
</style>
