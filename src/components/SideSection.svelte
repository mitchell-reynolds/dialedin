<script lang="ts" generics="T extends { id: string }">
  // A sidebar list that shows its first few items until asked for more, and
  // folds away under its title.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    title,
    items,
    empty,
    newLabel,
    onnew,
    row,
  }: { title: string; items: T[]; empty: string; newLabel: string; onnew: () => void; row: Snippet<[T]> } = $props();

  const TOP = 3;
  const key = $derived(`sidebar ${title}`);
  // svelte-ignore state_referenced_locally
  let view = $state(localStorage.getItem(key) ?? "top");

  function show(v: "folded" | "top" | "all") {
    view = v;
    localStorage.setItem(key, v);
  }
</script>

<section aria-label={title}>
  <header>
    <button class="fold" aria-expanded={view !== "folded"} onclick={() => show(view === "folded" ? "top" : "folded")}>
      {title}<Icon name={view === "folded" ? "right" : "down"} size={13} />
    </button>
    <button class="icon-btn" onclick={onnew} title={newLabel} aria-label={newLabel}><Icon name="plus" size={16} /></button>
  </header>
  {#if view !== "folded"}
    {#each view === "all" ? items : items.slice(0, TOP) as item (item.id)}
      {@render row(item)}
    {:else}
      <p>{empty}</p>
    {/each}
    {#if items.length > TOP}
      <button class="more" onclick={() => show(view === "all" ? "top" : "all")}>{view === "all" ? "Show less" : "Show more"}</button>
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
  .more:hover {
    color: var(--bone);
  }
  .more {
    height: 28px;
    padding: 0 10px;
    text-align: left;
  }
  p {
    padding: 2px 10px 4px;
  }
</style>
