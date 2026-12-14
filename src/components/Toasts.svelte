<script lang="ts">
  import { app, dismissToast } from "../lib/store.svelte";
</script>

<div class="toasts" aria-live="polite">
  {#each app.toasts as t (t.id)}
    <button class="toast" class:error={t.level === "error"} onclick={() => dismissToast(t.id)}>{t.message}</button>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: calc(var(--player-h) + 16px);
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    z-index: 50;
    pointer-events: none;
  }
  .toast {
    pointer-events: auto;
    max-width: 520px;
    padding: 9px 14px;
    border-radius: 9px;
    background: var(--bone);
    color: var(--ink);
    font-weight: 500;
    text-align: left;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.5);
  }
  .toast.error {
    background: #2a1e1c;
    color: #f3c9c3;
    outline: 1px solid rgba(224, 120, 108, 0.6);
  }
</style>
