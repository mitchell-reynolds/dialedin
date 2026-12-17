<script lang="ts">
  // One saved pomo or schedule in a list on a page. Every such list is made of
  // these, so they all look alike. A row with a `carried` can be dragged onto
  // the session or a schedule.
  import type { Snippet } from "svelte";
  import { carry } from "../lib/carry.svelte";
  import type { Ref } from "../lib/store.svelte";

  let {
    lead,
    name,
    sub = "",
    title,
    onclick,
    carried = null,
    end,
    actions,
  }: {
    /** The figure at the start: a pomo's minutes, a schedule's shape. */
    lead: Snippet;
    name: string;
    sub?: string;
    title?: string;
    onclick: () => void;
    carried?: Ref | null;
    /** At the end of the row's own button, such as a plus. */
    end?: Snippet;
    /** Buttons of their own, after the row's. */
    actions?: Snippet;
  } = $props();
</script>

<div class="row">
  <button class="main" {title} {onclick} onpointerdown={(e) => carried && carry(e, carried)}>
    <span class="lead">{@render lead()}</span>
    <span class="what">
      <span class="name truncate">{name}</span>
      {#if sub}<span class="sub truncate">{sub}</span>{/if}
    </span>
    {#if end}{@render end()}{/if}
  </button>
  {#if actions}<span class="actions">{@render actions()}</span>{/if}
</div>

<style>
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    border-radius: 8px;
  }
  .row:hover {
    background: var(--raise);
  }
  .main {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1;
    min-width: 0;
    min-height: 48px;
    padding-right: 10px;
    border-radius: 8px;
    color: var(--dim);
    text-align: left;
  }
  .main:hover {
    color: var(--bone);
  }
  .lead {
    display: grid;
    place-items: center;
    width: 52px;
    flex: none;
  }
  .what {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .name {
    color: var(--bone);
  }
  .sub {
    color: var(--ash);
    font-size: 12px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-right: 8px;
    flex: none;
  }
</style>
