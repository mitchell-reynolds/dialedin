<script lang="ts">
  // The two numbers at the top of the Session page and a schedule's page: the
  // block now (or first), large, and the one after it, smaller, in minutes.
  import type { PhaseKind } from "../lib/types";

  let {
    now,
    kind = null,
    then = null,
  }: { now: string; kind?: PhaseKind | null; then?: { kind: PhaseKind; min: number } | null } = $props();
</script>

<div class="times">
  <div class="figure now {kind ?? 'none'}" role="timer">{now}</div>
  {#if then}
    <div class="figure then {then.kind}" role="img" aria-label="Then {then.min} minutes of {then.kind}">{then.min}:00</div>
  {/if}
</div>

<style>
  .times {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 24px;
    line-height: 0.8;
    margin-bottom: 34px;
  }
  .now {
    font-size: min(21cqw, 188px);
  }
  .then {
    font-size: min(11cqw, 96px);
  }
  .focus {
    color: var(--focus);
  }
  .recharge {
    color: var(--recharge);
  }
  .none {
    color: var(--dim);
  }
</style>
