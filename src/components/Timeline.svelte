<script lang="ts">
  // The schedule drawn as measures. Focus is solid, rest is open. A thin barline
  // separates pomos and a double barline marks the end, as in sheet music.
  import type { PhaseKind } from "../lib/types";

  interface Block {
    kind: PhaseKind;
    entry: number;
    start_ms: number;
    end_ms: number;
    state?: string;
    source?: { name: string };
  }

  // `plan` draws every block at full strength (a preview, nothing has run yet).
  // With `onpick`, blocks whose music can still change are buttons.
  let {
    blocks,
    now = null,
    height = 14,
    plan = false,
    onpick,
  }: {
    blocks: Block[];
    now?: number | null;
    height?: number;
    plan?: boolean;
    onpick?: (index: number) => void;
  } = $props();

  function canPick(b: Block) {
    return !!onpick && (b.state === "upcoming" || (b.state === "current" && b.kind === "rest"));
  }

  const start = $derived(blocks.length ? blocks[0].start_ms : 0);
  const end = $derived(blocks.length ? blocks[blocks.length - 1].end_ms : 1);
  const total = $derived(Math.max(1, end - start));
  const head = $derived(now == null ? null : Math.max(0, Math.min(1, (now - start) / total)));
</script>

<div class="timeline" class:plan style:height="{height}px" role={onpick ? "group" : "img"} aria-label="Schedule timeline">
  {#each blocks as b, i (i)}
    {@const w = Math.max(0, b.end_ms - b.start_ms) / total}
    {#if b.kind === "focus" && i > 0}
      <i class="bar" class:group={blocks[i - 1].entry !== b.entry}></i>
    {/if}
    {@const pick = canPick(b)}
    <svelte:element
      this={pick ? "button" : "span"}
      role={pick ? "button" : undefined}
      class="block {b.kind}"
      class:pick
      title={pick ? `${b.source?.name}. Click to change the music.` : b.source?.name}
      aria-label={pick ? `Change the music of block ${i + 1}, ${b.kind}, ${b.source?.name}` : undefined}
      onclick={pick ? () => onpick?.(i) : undefined}
      class:done={b.state === "done"} class:current={b.state === "current"}
      style:flex-grow={w}
    >
      {#if b.state === "current" && now != null}
        {@const p = Math.max(0, Math.min(1, (now - b.start_ms) / Math.max(1, b.end_ms - b.start_ms)))}
        <span class="fill" style:width="{p * 100}%"></span>
      {/if}
    </svelte:element>
  {/each}
  <i class="bar"></i><i class="bar final"></i>
  {#if head != null}
    <span class="sr">{Math.round(head * 100)}% through</span>
  {/if}
</div>

<style>
  .timeline {
    display: flex;
    align-items: stretch;
    gap: 3px;
    width: 100%;
    position: relative;
  }
  .block {
    flex: 1 1 0;
    min-width: 2px;
    border-radius: 2px;
    position: relative;
    overflow: hidden;
  }
  .block.pick:hover {
    outline: 1px solid var(--bone);
    outline-offset: 2px;
  }
  .block.focus {
    background: rgba(250, 249, 245, 0.2);
  }
  .block.rest {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--rest) 45%, transparent);
  }
  .block.focus.done,
  .plan .block.focus {
    background: var(--focus);
  }
  .plan .block.rest {
    box-shadow: inset 0 0 0 1.5px var(--rest);
  }
  .block.rest.done {
    background: var(--rest);
    box-shadow: none;
  }
  .fill {
    position: absolute;
    inset: 0 auto 0 0;
  }
  .focus .fill {
    background: var(--focus);
  }
  .rest .fill {
    background: var(--rest);
  }
  .bar {
    width: 1px;
    background: var(--line-strong);
    margin: -3px 2px;
    flex: none;
  }
  .bar.group {
    background: var(--ash);
  }
  .bar.final {
    width: 3px;
    background: var(--ash);
    margin-left: -2px;
    border-radius: 1px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
