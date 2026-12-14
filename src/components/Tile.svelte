<script lang="ts">
  import { app, choose, play } from "../lib/store.svelte";
  import type { Source } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let { source, onopen }: { source: Source; onopen: () => void } = $props();
  const picking = $derived(app.picking);
</script>

<div class="tile">
  <button class="open" onclick={onopen}>
    <Cover src={source.image_url} name={source.name} fluid round={source.kind === "artist"} icon={source.kind === "liked" ? "heart" : null} />
    <span class="name truncate">{source.name}</span>
    <span class="sub truncate">{source.subtitle ?? ""}</span>
  </button>
  {#if picking}
    <button class="act pill light" onclick={() => choose(source)}>Use</button>
  {:else}
    <button class="act round" onclick={() => play(source)} aria-label="Play {source.name}"><Icon name="play" size={18} /></button>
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
  .act {
    position: absolute;
    right: 20px;
    top: calc(100% - 118px);
    opacity: 0;
    transform: translateY(4px);
    transition:
      opacity 0.12s,
      transform 0.12s;
    box-shadow: 0 8px 18px rgba(0, 0, 0, 0.5);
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
  .act:focus-visible {
    opacity: 1;
    transform: none;
  }
</style>
