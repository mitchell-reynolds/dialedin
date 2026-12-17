<script lang="ts">
  // Start a schedule: it becomes the session. When that would end a running
  // session, or drop pomos on the Session page that were never saved, it asks
  // first, in place and in a few words.
  import { app, start, startReplaces, type Setup } from "../lib/store.svelte";

  let { setup, big = false, disabled = false }: { setup: Setup; big?: boolean; disabled?: boolean } = $props();
  let asking = $state(false);

  // The second click of a double click lands where the next button appears.
  function ask(e: MouseEvent) {
    if (e.detail > 1) return;
    if (startReplaces()) asking = true;
    else void start(setup);
  }

  function confirm(e: MouseEvent) {
    if (e.detail > 1) return;
    asking = false;
    void start(setup);
  }
</script>

<svelte:window onkeydown={(e) => asking && e.key === "Escape" && (asking = false)} />

<span class="start" class:big>
  {#if asking}
    <span class="ask" role="alert">This replaces your current session.</span>
    <span class="choices">
      <button class="btn" class:big onclick={() => (asking = false)}>Cancel</button>
      <button class="btn primary" class:big onclick={confirm}>Start new session</button>
    </span>
  {:else}
    <button class="btn" class:primary={big} class:big disabled={disabled || app.starting} onclick={ask}>
      {app.starting ? "Starting" : "Start schedule"}
    </button>
  {/if}
</span>

<style>
  .start {
    display: inline-flex;
    align-items: center;
    gap: 10px;
  }
  .start.big {
    flex-direction: column;
    align-items: flex-end;
  }
  .ask {
    color: var(--bone);
  }
  .big .ask {
    font-size: 14px;
  }
  .choices {
    display: flex;
    gap: 8px;
  }
</style>
