<script lang="ts">
  // Start a schedule: it becomes the session. When that would end a session
  // that is running, it asks first, in place and in a few words.
  import { app, live, start } from "../lib/store.svelte";
  import type { Schedule } from "../lib/types";

  let { schedule, primary = false, disabled = false }: { schedule: Schedule; primary?: boolean; disabled?: boolean } = $props();
  let asking = $state(false);

  // The second click of a double click lands where the next button appears.
  function ask(e: MouseEvent) {
    if (e.detail > 1) return;
    if (live()) asking = true;
    else void start(schedule);
  }

  function confirm(e: MouseEvent) {
    if (e.detail > 1) return;
    asking = false;
    void start(schedule);
  }
</script>

<svelte:window onkeydown={(e) => asking && e.key === "Escape" && (asking = false)} />

<span class="start">
  {#if asking}
    <span class="ask" role="alert">This replaces your current session.</span>
    <button class="btn" onclick={() => (asking = false)}>Cancel</button>
    <button class="btn primary" onclick={confirm}>Start new session</button>
  {:else}
    <button class="btn" class:primary disabled={disabled || app.starting} onclick={ask}>
      {app.starting ? "Starting" : "Start schedule"}
    </button>
  {/if}
</span>

<style>
  .start {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  .ask {
    color: var(--bone);
  }
</style>
