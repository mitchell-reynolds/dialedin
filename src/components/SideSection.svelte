<script lang="ts" generics="T extends { id: string }">
  // A sidebar list: its newest few items, folded away under its title, and a
  // way to the page that has them all.
  import type { Snippet } from "svelte";
  import { app, go } from "../lib/store.svelte";
  import type { Route } from "../lib/types";
  import Icon from "./Icon.svelte";

  let {
    title,
    items,
    empty,
    newLabel,
    onnew,
    all,
    first,
    row,
  }: {
    title: string;
    items: T[];
    empty: string;
    newLabel: string;
    onnew: () => void;
    /** The page with every item. */
    all: Route;
    /** Something above the items. */
    first?: Snippet;
    row: Snippet<[T]>;
  } = $props();

  const TOP = 3;
  const key = $derived(`sidebar ${title}`);
  // svelte-ignore state_referenced_locally
  let folded = $state(localStorage.getItem(key) === "folded");

  function fold() {
    folded = !folded;
    localStorage.setItem(key, folded ? "folded" : "top");
  }
</script>

<section aria-label={title}>
  <header>
    <button class="fold" aria-expanded={!folded} onclick={fold}>
      {title}<Icon name={folded ? "right" : "down"} size={13} />
    </button>
    <button class="icon-btn" onclick={onnew} title={newLabel} aria-label={newLabel}><Icon name="plus" size={16} /></button>
  </header>
  {#if !folded}
    {@render first?.()}
    {#each items.slice(0, TOP) as item (item.id)}
      {@render row(item)}
    {:else}
      {#if empty}<p>{empty}</p>{/if}
    {/each}
    {#if items.length > TOP}
      <button class="more" aria-current={app.route.name === all.name ? "page" : undefined} onclick={() => go(all)}>Show more</button>
    {/if}
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 18px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 4px 0 10px;
  }
  .fold {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: 1;
    height: 30px;
  }
  .fold,
  .more,
  p {
    color: var(--ash);
    font-size: 12px;
  }
  .fold :global(svg) {
    opacity: 0;
  }
  .fold:hover :global(svg),
  .fold:focus-visible :global(svg),
  .fold[aria-expanded="false"] :global(svg) {
    opacity: 1;
  }
  .fold:hover,
  .more:hover,
  .more[aria-current="page"] {
    color: var(--bone);
  }
  .more {
    height: 28px;
    padding: 0 10px;
    border-radius: 8px;
    text-align: left;
  }
  p {
    padding: 2px 10px 4px;
  }
</style>
