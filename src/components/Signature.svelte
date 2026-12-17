<script lang="ts">
  // A pomo as a fraction: focus minutes over recharge minutes.
  import type { Pomo } from "../lib/types";

  let { pomo, size = 28, inline = false }: { pomo: Pick<Pomo, "focus" | "recharge">; size?: number; inline?: boolean } = $props();
  const focus = $derived(Math.round(pomo.focus.secs / 60));
  const recharge = $derived(Math.round(pomo.recharge.secs / 60));
</script>

<span class="sig figure" class:inline style:font-size="{size}px" role="img" aria-label="{focus} minutes focus, {recharge} minutes recharge">
  <span>{focus}</span>{#if inline}<i>/</i>{/if}<span class="r">{recharge}</span>
</span>

<style>
  .sig {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    line-height: 0.95;
    color: var(--focus);
    flex: none;
  }
  .inline {
    flex-direction: row;
  }
  .r {
    color: var(--recharge);
  }
  i {
    font-style: normal;
    color: var(--dim);
    margin: 0 0.08em;
  }
</style>
