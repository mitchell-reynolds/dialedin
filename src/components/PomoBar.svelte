<script lang="ts" module>
  import type { PhaseKind } from "../lib/types";

  export interface Item {
    key: string | number;
    /** Already started, so it stays where it is. */
    fixed?: boolean;
    /** `left` is the share of the block still to come, 0 to 1. */
    blocks: { kind: PhaseKind; ms: number; left: number; music: string }[];
  }
</script>

<script lang="ts">
  // A session or a schedule as a row of pomos, each a focus part and a
  // recharge part. What is still to come is bright, what is over is faint.
  // Click a part to pick it. Hold a pomo to lift it: sideways moves it, well
  // below the bar deletes it. A dashed box at the right end adds a pomo; with
  // no pomos yet, the box is the whole row and says so.
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    items,
    label,
    hint = "",
    onpick,
    onmove,
    onremove,
    onadd,
    blank = "",
  }: {
    items: Item[];
    /** What the bar is, for screen readers: "Session" or "Schedule". */
    label: string;
    hint?: string;
    onpick?: (at: number, block: number) => void;
    /** `to` counts only the pomos that have not started. */
    onmove?: (at: number, to: number) => void;
    onremove?: (at: number) => void;
    /** The box that adds a pomo was pressed. */
    onadd?: (box: HTMLElement) => void;
    /** What the box says while there are no pomos. */
    blank?: string;
  } = $props();

  const GAP = 8;
  const HOLD_MS = 160;
  const SETTLE_MS = 160;
  const MOVED_PX = 5;
  /** How far below the bar a pomo has to be for letting go to delete it. */
  const AWAY_PX = 36;

  const first = $derived(items.findIndex((i) => !i.fixed));
  let bar = $state<HTMLElement>();
  let lift = $state<{ at: number; to: number; dx: number; dy: number; away: boolean; settling: boolean } | null>(null);
  /** Where every pomo was when the lifted one left the bar. */
  let slots: { left: number; right: number; mid: number }[] = [];
  /** The pointer ends a drag with a click, which must not pick anything. */
  let swallow = false;

  function pickUp(at: number) {
    slots = [...bar!.children].map((c) => {
      const { offsetLeft: left, offsetWidth: width } = c as HTMLElement;
      return { left, right: left + width, mid: left + width / 2 };
    });
    lift = { at, to: at, dx: 0, dy: 0, away: false, settling: false };
  }

  function drag(dx: number, dy: number) {
    if (!lift) return;
    const { at } = lift;
    const mid = slots[at].mid + dx;
    const away = dy > bar!.offsetHeight + AWAY_PX;
    let to = at;
    while (!away && to > first && mid < slots[to - 1].mid) to -= 1;
    while (!away && to < slots.length - 1 && mid > slots[to + 1].mid) to += 1;
    lift = { ...lift, to, dx, dy, away };
  }

  /** Glide to where the pomo will be, then make it so. */
  function drop(keep: boolean) {
    if (!lift) return;
    const { at, to, away } = lift;
    const { key } = items[at];
    if (!keep) lift = { ...lift, to: at, dx: 0, dy: 0, away: false, settling: true };
    else if (away) lift.settling = true;
    else lift = { ...lift, dx: to > at ? slots[to].right - slots[at].right : slots[to].left - slots[at].left, dy: 0, settling: true };
    setTimeout(() => {
      lift = null;
      // Its turn may have come while it was in the air.
      if (!keep || items[at]?.key !== key || items[at].fixed) return;
      if (away) onremove?.(at);
      else if (to !== at) onmove?.(at, Math.max(0, to - first));
    }, SETTLE_MS);
  }

  function press(e: PointerEvent, at: number) {
    swallow = false;
    if (e.button !== 0 || lift || items[at].fixed || !onmove) return;
    const el = e.currentTarget as HTMLElement;
    const box = el.getBoundingClientRect();
    const room = el.closest(".page")!.getBoundingClientRect();
    const within = (d: number, min: number, max: number) => Math.max(min, Math.min(max, d));
    const hold = setTimeout(() => pickUp(at), HOLD_MS);
    const done = new AbortController();
    let moved = false;

    const finish = (keep: boolean, heldMs = 0) => {
      clearTimeout(hold);
      done.abort();
      swallow = moved || heldMs > 500;
      if (moved) drop(keep);
      else lift = null;
    };
    const on = { signal: done.signal };
    window.addEventListener(
      "pointermove",
      (m) => {
        const [dx, dy] = [m.clientX - e.clientX, m.clientY - e.clientY];
        if (!moved && Math.hypot(dx, dy) < MOVED_PX) return;
        moved = true;
        if (!lift) pickUp(at);
        drag(within(dx, room.left - box.left, room.right - box.right), within(dy, room.top - box.top, room.bottom - box.bottom));
      },
      on,
    );
    window.addEventListener("pointerup", (u) => finish(true, u.timeStamp - e.timeStamp), on);
    window.addEventListener("pointercancel", () => finish(false), on);
    window.addEventListener("keydown", (k) => k.key === "Escape" && finish(false), on);
  }

  /** How far a pomo steps aside for the lifted one. */
  function aside(at: number): number {
    if (!lift) return 0;
    const step = slots[lift.at].right - slots[lift.at].left + GAP;
    if (at > lift.at && (lift.away || at <= lift.to)) return -step;
    return at < lift.at && at >= lift.to ? step : 0;
  }

  async function key(e: KeyboardEvent, at: number) {
    if (items[at].fixed) return;
    const el = e.currentTarget as HTMLElement;
    if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      e.preventDefault();
      const to = at - first + (e.key === "ArrowLeft" ? -1 : 1);
      if (to < 0 || to >= items.length - first) return;
      onmove?.(at, to);
      await tick();
      el.focus();
    } else if (e.key === "Delete" || e.key === "Backspace") {
      onremove?.(at);
    }
  }

  function click(e: MouseEvent) {
    if (swallow && e.detail > 0) e.stopPropagation();
    swallow = false;
  }
</script>

<div class="strip">
  {#if items.length}
    <div class="bar" class:sorting={lift} style:gap="{GAP}px" bind:this={bar} role="group" aria-label={label} onclickcapture={click}>
      {#each items as item, at (item.key)}
        {@const held = lift?.at === at ? lift : null}
        <div
          class="pomo"
          class:movable={!item.fixed && onmove}
          class:held
          class:settling={held?.settling}
          class:away={held?.away}
          style:flex-grow={item.blocks.reduce((ms, b) => ms + b.ms, 0)}
          style:translate={held ? `${held.dx}px ${held.dy}px` : lift ? `${aside(at)}px` : undefined}
          role="presentation"
          onpointerdown={(e) => press(e, at)}
        >
          {#each item.blocks as b, i}
            <button
              class="block {b.kind}"
              style:flex-grow={b.ms}
              style:--left="{b.left * 100}%"
              disabled={b.left === 0 || !onpick}
              title={[b.music, b.left > 0 && !item.fixed ? hint : ""].filter(Boolean).join(". ")}
              aria-label="{b.kind === 'focus' ? 'Focus' : 'Recharge'}, {Math.round(b.ms / 60_000)} minutes, {b.music}"
              onclick={() => onpick?.(at, i)}
              onkeydown={(e) => key(e, at)}
            ></button>
          {/each}
        </div>
      {/each}
    </div>
  {/if}
  {#if onadd}
    <button class="add" class:wide={!items.length} title={items.length ? "Add a pomo" : undefined} aria-label="Add a pomo" onclick={(e) => onadd(e.currentTarget)}>
      {#if items.length}<Icon name="plus" size={18} />{:else}{blank}{/if}
    </button>
  {:else if !items.length}
    <div class="add wide">{blank}</div>
  {/if}
</div>

<style>
  .strip {
    display: flex;
    gap: 8px;
    height: 64px;
  }
  .bar {
    display: flex;
    flex: 1;
    min-width: 0;
  }
  .add {
    display: grid;
    place-items: center;
    width: 44px;
    flex: none;
    border: 1px dashed var(--line-strong);
    border-radius: 10px;
    color: var(--ash);
  }
  .add.wide {
    flex: 1;
    padding: 0 12px;
  }
  button.add:hover {
    border-color: rgba(250, 249, 245, 0.7);
    color: var(--bone);
  }
  .pomo {
    display: flex;
    gap: 2px;
    flex: 1 1 0;
    min-width: 10px;
    border-radius: 10px;
    overflow: hidden;
    /* Keeps what a lifted pomo passes over out of the gap between its blocks. */
    background: var(--panel);
  }
  .movable {
    touch-action: none;
    cursor: grab;
  }
  .block {
    --tone: var(--focus);
    --over: color-mix(in srgb, var(--tone) 22%, var(--panel));
    flex: 1 1 0;
    min-width: 2px;
    cursor: inherit;
    background: linear-gradient(90deg, var(--over) calc(100% - var(--left)), var(--tone) 0);
  }
  .block.recharge {
    --tone: var(--recharge);
  }
  .block:hover:not(:disabled) {
    filter: brightness(0.9);
  }
  .block:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: -5px;
  }
  .sorting .pomo:not(.held) {
    transition: translate 0.16s ease;
  }
  .held {
    position: relative;
    z-index: 5;
    cursor: grabbing;
    scale: 1.03;
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.5);
    transition:
      scale 0.12s ease,
      box-shadow 0.12s ease,
      opacity 0.12s ease;
  }
  .held.away {
    opacity: 0.3;
  }
  .held.settling {
    scale: 1;
    box-shadow: none;
    transition:
      translate 0.16s ease,
      scale 0.16s ease,
      opacity 0.16s ease;
  }
  .held.settling.away {
    opacity: 0;
  }
</style>
