<script lang="ts">
  // A split written the way sheet music writes a time signature: focus minutes
  // over rest minutes. The side that is playing is lit.
  import type { PhaseKind } from "../lib/types";

  let {
    focus,
    rest,
    active = null,
    size = 28,
  }: { focus: number; rest: number; active?: PhaseKind | null; size?: number } = $props();
</script>

<div class="sig" style:font-size="{size}px" aria-label="{focus} minutes focus, {rest} minutes rest">
  <span class="f" class:lit={active === "focus"} class:unlit={active === "rest"}>{focus}</span>
  <span class="r" class:lit={active === "rest"} class:unlit={active === "focus"}>{rest > 0 ? rest : "0"}</span>
</div>

<style>
  .sig {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    font-family: var(--display);
    font-weight: 800;
    font-variant-numeric: lining-nums;
    line-height: 0.92;
    letter-spacing: -0.01em;
    color: var(--text);
    flex: none;
  }
  .r {
    color: var(--ash);
  }
  .f.lit {
    color: var(--focus);
  }
  .r.lit {
    color: var(--rest);
  }
  .unlit {
    color: var(--dim);
  }
  span {
    transition: color 0.6s ease;
  }
</style>
