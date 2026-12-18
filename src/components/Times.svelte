<script lang="ts">
  // The two numbers at the top of the Session page and a schedule's page: the
  // block now (or first), large, and the one after it, smaller. In a running
  // session the large one takes a right-click, to add or take off minutes,
  // and a click on the small one goes to that block. The large one is a
  // button so the keyboard reaches that menu too; a press of the mouse on it
  // does nothing.
  import { menu } from "../lib/menu.svelte";
  import type { PhaseKind } from "../lib/types";

  let {
    now,
    kind = null,
    then = null,
    onadjust,
    onnext,
  }: {
    now: string;
    kind?: PhaseKind | null;
    then?: { kind: PhaseKind; min: number } | null;
    onadjust?: (e: MouseEvent) => void;
    onnext?: () => void;
  } = $props();

  const next = $derived(then && (then.kind === "focus" ? "Focus" : "Recharge"));
</script>

<div class="times">
  {#if onadjust}
    <button
      class="figure now {kind ?? 'none'}"
      aria-haspopup="menu"
      aria-label="{now} left. Add or take off 5 minutes"
      data-tip={menu.open ? undefined : "Right-click to add 5 minutes"}
      oncontextmenu={onadjust}
      onclick={(e) => e.detail === 0 && onadjust(e)}>{now}</button
    >
  {:else}
    <div class="figure now {kind ?? 'none'}" role="timer">{now}</div>
  {/if}
  {#if then && onnext}
    <button class="figure then {then.kind}" data-tip="Go to next {next}" aria-label="Go to next {next}, {then.min} minutes" onclick={(e) => e.detail < 2 && onnext()}>{then.min}:00</button>
  {:else if then}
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
    margin-bottom: clamp(18px, 4.5vh, 34px);
  }
  /* The numbers follow the window, by its width and by its height, down to a
     size that still reads as the largest thing on the page. */
  .now {
    font-size: clamp(54px, min(21cqw, 27vh), 188px);
  }
  .then {
    font-size: clamp(30px, min(11cqw, 14vh), 96px);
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
  button.then {
    line-height: inherit;
    cursor: pointer;
    /* Room around the number, so the pointer does not have to be on a digit. */
    padding: 0.16em 0.12em;
    margin: -0.16em -0.12em;
    border-radius: 12px;
  }
  button.then:hover {
    background: rgba(250, 249, 245, 0.06);
  }

  /* A hint, once the pointer has rested there. */
  [data-tip] {
    position: relative;
  }
  [data-tip]::after {
    content: attr(data-tip);
    position: absolute;
    top: calc(100% + 6px);
    z-index: 20;
    padding: 5px 9px;
    border-radius: 6px;
    background: var(--select);
    outline: 1px solid var(--line-strong);
    color: var(--bone);
    font: 12px/1.3 var(--ui);
    letter-spacing: 0;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    transition: opacity 0.12s;
  }
  .now::after {
    left: 0;
  }
  .then::after {
    right: 0;
  }
  [data-tip]:hover::after {
    opacity: 1;
    transition-delay: 0.3s;
  }
  .now[data-tip]:hover::after {
    transition-delay: 1.4s;
  }
</style>
