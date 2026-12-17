<script lang="ts">
  import { app, cancelPick } from "../lib/store.svelte";
</script>

{#if app.picking}
  <div class="pick" class:recharge={app.picking.side === "recharge"}>
    <span>Choosing <b>{app.picking.side === "focus" ? "focus music" : "recharge sounds"}</b>. Open a playlist, album or artist, or press Use on any tile.</span>
    <button class="btn" onclick={cancelPick}>Cancel</button>
  </div>
{/if}

<style>
  .pick {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 10px 16px 10px 32px;
    background: var(--select);
    border-bottom: 1px solid rgba(250, 249, 245, 0.55);
    color: var(--text);
    flex: none;
  }
  b {
    color: var(--focus);
    font-weight: 600;
  }
  .recharge b {
    color: var(--recharge);
  }
</style>
