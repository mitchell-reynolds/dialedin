<script lang="ts">
  // The Session page: the session that runs, how the last one went, or the
  // pomos being put together for the next one. Those stay while other pages
  // are open.
  import { dropzone } from "../lib/carry.svelte";
  import { addToSession, app, call, editPomo, live, pickFor, rearrangeSession, secsLeft, session, start } from "../lib/store.svelte";
  import { clock, countdown, span } from "../lib/time";
  import type { PhaseView } from "../lib/types";
  import Builder from "./Builder.svelte";
  import PomoBar, { type Item } from "./PomoBar.svelte";
  import Times from "./Times.svelte";

  /** How many of the blocks that follow are listed. */
  const NEXT = 5;

  const s = $derived(session());
  const run = $derived(live());
  const cur = $derived(run ? run.phases[run.current] : null);
  const later = $derived(run ? run.phases.slice(run.current + 1, run.current + 1 + NEXT) : []);
  const next = $derived(later[0]);

  function left(p: PhaseView): number {
    if (s?.status === "done" || p.state === "upcoming") return 1;
    if (p.state === "done") return 0;
    return Math.max(0, Math.min(1, (p.end_ms - app.now) / Math.max(1, p.end_ms - p.start_ms)));
  }

  const items = $derived.by(() => {
    const items: Item[] = [];
    for (const p of s?.phases ?? []) {
      const block = { kind: p.kind, ms: p.end_ms - p.start_ms, left: left(p), music: p.source.name };
      const last = items[items.length - 1];
      if (last?.key === p.entry) last.blocks.push(block);
      // A pomo has started once its first block has.
      else items.push({ key: p.entry, fixed: p.state !== "upcoming", blocks: [block] });
    }
    return items;
  });

  function pickBlock(at: number, block: number) {
    const p = s!.phases.filter((p) => p.entry === items[at].key)[block];
    pickFor({ target: "session", side: p.kind, index: p.index });
  }

  const focusDone = $derived(s?.phases.filter((p) => p.kind === "focus" && p.state === "done").length ?? 0);
  const minutes = (ms: number) => Math.round(ms / 60_000);

  async function runAgain() {
    await call("session.dismiss");
    await start(app.draft);
  }
</script>

{#if s && s.status === "done"}
  <div class="page">
    <h1 class="page-title">Session complete</h1>
    <p class="lede">
      {span(Math.round((s.ends_at_ms - s.started_at_ms) / 1000))} from {clock(s.started_at_ms)} to {clock(s.ends_at_ms)}, with
      {focusDone} Focus {focusDone === 1 ? "Block" : "Blocks"}.
    </p>
    <div class="over"><PomoBar {items} label="Session" /></div>
    <div class="row">
      <button class="btn primary" onclick={() => call("session.dismiss")}>Done</button>
      <button class="btn" onclick={runAgain}>Run it again</button>
    </div>
  </div>
{:else if run && cur}
  <div class="page board" use:dropzone={(ref) => addToSession(ref)}>
    <Times now={countdown(secsLeft())} kind={cur.kind} then={next && { kind: next.kind, min: minutes(next.end_ms - next.start_ms) }} />
    <PomoBar
      {items}
      label="Session"
      hint="Click to change the music, hold to move the pomo, drag it down to delete it"
      onpick={pickBlock}
      onmove={(at, to) => rearrangeSession(Number(items[at].key), to)}
      onremove={(at) => rearrangeSession(Number(items[at].key), null)}
    />
    <section class="board-list" aria-label="Up next">
      <h2>Up next</h2>
      {#each later as p (p.index)}
        <div class="block">
          <i class="dot {p.kind}"></i>
          <span class="what">
            <span class="name truncate">{p.source.name}</span>
            <span class="sub truncate">{p.kind === "focus" ? "Focus" : "Recharge"} Block, {minutes(p.end_ms - p.start_ms)} min</span>
          </span>
          <span class="sub num">{clock(p.start_ms)}</span>
        </div>
      {:else}
        <p class="sub">This is the last block of your session.</p>
      {/each}
    </section>
    <div class="board-side">
      {#if next}<button class="btn" onclick={() => call("session.skip")}>Go to {next.kind}</button>{/if}
      {#if !run.anchored}<button class="btn" onclick={() => call("session.extend", { ms: 300_000 })}>+5 min</button>{/if}
      <button class="btn" onclick={() => editPomo(undefined, "session")}>Add pomo</button>
    </div>
    <div class="board-end">
      <p class="ends num">Session ends {clock(run.ends_at_ms)}</p>
      <button class="btn" onclick={() => call("session.stop")}>End session</button>
    </div>
  </div>
{:else}
  <Builder setup={app.draft} />
{/if}

<style>
  /* Small enough that all of them show in the smallest window. */
  .block {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 42px;
  }
  .dot {
    width: 8px;
    height: 8px;
    margin: 0 4px;
    border-radius: 50%;
    background: var(--focus);
    flex: none;
  }
  .dot.recharge {
    background: var(--recharge);
  }
  .what {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .name {
    color: var(--bone);
  }
  .sub {
    color: var(--ash);
    font-size: 12px;
  }
  .ends {
    font-size: 16px;
    color: var(--bone);
  }
  .over {
    margin-top: 30px;
  }
  .row {
    display: flex;
    gap: 8px;
    margin-top: 26px;
  }
</style>
