<script lang="ts">
  // A schedule at a glance: its blocks in a strip, as long as they are.
  import type { Pomo } from "../lib/types";

  let { pomos, width = 76 }: { pomos: Pomo[]; width?: number } = $props();
</script>

<span class="shape" class:empty={pomos.length === 0} style:width="{width}px" aria-hidden="true">
  {#each pomos as p}
    <i class="focus" style:flex-grow={p.focus.secs}></i>
    {#if p.recharge.secs > 0}<i class="recharge" style:flex-grow={p.recharge.secs}></i>{/if}
  {/each}
</span>

<style>
  .shape {
    display: flex;
    gap: 1px;
    height: 8px;
    border-radius: 2px;
    overflow: hidden;
    flex: none;
  }
  .empty {
    background: var(--select);
  }
  i {
    flex: 1 1 0;
  }
  .focus {
    background: var(--focus);
  }
  .recharge {
    background: var(--recharge);
    margin-right: 1px;
  }
</style>
