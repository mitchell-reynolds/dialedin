<script lang="ts">
  import { rpc } from "../lib/backend";
  import {
    PRESETS,
    addToStack,
    app,
    buildPlan,
    clearStack,
    editSplit,
    moveEntry,
    setFinishAt,
    setRepeat,
    startStack,
  } from "../lib/store.svelte";
  import { clock, nextClockTime, span } from "../lib/time";
  import type { Preview, Split } from "../lib/types";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";
  import Timeline from "./Timeline.svelte";

  let preview = $state<Preview | null>(null);
  let finishText = $state(app.draft.finish_at ?? "");
  let useFinish = $state(!!app.draft.finish_at);

  const rows = $derived(
    app.draft.entries
      .map((e, index) => ({ index, repeat: e.repeat, split: app.splits.find((s) => s.id === e.split_id) }))
      .filter((r): r is { index: number; repeat: number; split: Split } => !!r.split),
  );
  const finishValid = $derived(!useFinish || nextClockTime(finishText, app.now) != null);
  const minute = $derived(Math.floor(app.now / 30000));
  const planKey = $derived(JSON.stringify([app.draft, app.splits.map((s) => [s.id, s.focus.secs, s.rest.secs])]));

  $effect(() => {
    void planKey;
    void minute;
    if (rows.length === 0) {
      preview = null;
      return;
    }
    let stale = false;
    rpc<Preview>("session.preview", { plan: buildPlan() })
      .then((p) => !stale && (preview = p))
      .catch(() => {});
    return () => (stale = true);
  });

  function onFinishInput() {
    if (!useFinish) return setFinishAt(null);
    if (nextClockTime(finishText, app.now) != null) setFinishAt(finishText.trim());
  }

  function toggleFinish() {
    useFinish = !useFinish;
    if (useFinish && !finishText) {
      // Suggest the natural end of the stack, rounded up to five minutes.
      const end = preview?.end_ms ?? app.now + 3600_000;
      finishText = clock(Math.ceil(end / 300_000) * 300_000);
    }
    onFinishInput();
  }

  function musicLine(s: Split) {
    const f = s.focus.source?.name ?? "no focus music yet";
    if (s.rest.secs === 0) return f;
    return `${f}, then ${s.rest.source?.name ?? "no rest music yet"}`;
  }
</script>

<div class="page">
  {#if app.splits.length === 0}
    <h1 class="page-title">Start with a split</h1>
    <p class="lede">
      A split is a block of focus and a block of rest, each with its own music. Pick a rhythm to begin. You choose the
      playlists next, and you can change the minutes.
    </p>
    <div class="presets">
      {#each PRESETS as p}
        <button class="preset" onclick={() => editSplit(undefined, p)}>
          <Signature focus={p.focus} rest={p.rest} size={34} />
          <span class="pname">{p.name}</span>
          <span class="pnote">{p.note}</span>
        </button>
      {/each}
    </div>
  {:else}
    <header>
      <div>
        <h1 class="page-title">Stack</h1>
        <p class="lede">Line up the splits you want to work through. They play in this order.</p>
      </div>
    </header>

    <ol class="rows">
      {#each rows as r (r.index)}
        <li class="row">
          <Signature focus={Math.round(r.split.focus.secs / 60)} rest={Math.round(r.split.rest.secs / 60)} size={24} />
          <button class="what" onclick={() => editSplit(r.split)} title="Edit this split">
            <span class="name truncate">{r.split.name}</span>
            <span class="music truncate">{musicLine(r.split)}</span>
          </button>
          <span class="total num">{span((r.split.focus.secs + r.split.rest.secs) * r.repeat)}</span>
          <div class="stepper" title="How many times in a row">
            <button class="icon-btn" onclick={() => setRepeat(r.index, r.repeat - 1)} aria-label="One fewer"><Icon name="minus" size={15} /></button>
            <span class="num count">{r.repeat}</span>
            <button class="icon-btn" onclick={() => setRepeat(r.index, r.repeat + 1)} aria-label="One more"><Icon name="plus" size={15} /></button>
          </div>
          <div class="order">
            <button class="icon-btn" disabled={r.index === 0} onclick={() => moveEntry(r.index, -1)} aria-label="Move up"><Icon name="up" size={15} /></button>
            <button class="icon-btn" disabled={r.index === app.draft.entries.length - 1} onclick={() => moveEntry(r.index, 1)} aria-label="Move down"><Icon name="down" size={15} /></button>
            <button class="icon-btn" onclick={() => setRepeat(r.index, 0)} aria-label="Remove from the stack"><Icon name="x" size={15} /></button>
          </div>
        </li>
      {:else}
        <li class="none">The stack is empty. Add a split below.</li>
      {/each}
    </ol>

    <div class="adders">
      {#each app.splits as s (s.id)}
        <button class="btn" onclick={() => addToStack(s.id)}><Icon name="plus" size={15} />{s.name}</button>
      {/each}
      <button class="btn quiet" onclick={() => editSplit()}>New split</button>
      {#if rows.length > 0}<button class="btn quiet" onclick={clearStack}>Clear</button>{/if}
    </div>

    {#if preview && rows.length > 0}
      <section class="plan">
        <Timeline blocks={preview.blocks} height={16} plan />
        <div class="ends">
          <span>Starts now, {clock(preview.start_ms)}</span>
          <span class="num">{span(Math.round((preview.end_ms - preview.start_ms) / 1000))}</span>
          <span>{useFinish ? "Ends" : "Ends about"} {clock(preview.end_ms)}</span>
        </div>

        <div class="finish">
          <label class="check">
            <input type="checkbox" checked={useFinish} onchange={toggleFinish} />
            <span>Finish at a set time</span>
          </label>
          {#if useFinish}
            <input
              class="field time num"
              class:bad={!finishValid}
              bind:value={finishText}
              oninput={onFinishInput}
              placeholder="17:00"
              inputmode="numeric"
              maxlength="5"
              aria-label="Finish time, 24 hour"
            />
            <span class="fit muted">
              {#if !finishValid}
                Use 24-hour time, like 17:00.
              {:else if !preview.fits}
                {span(preview.nominal_ms / 1000)} of blocks will not fit. The stack stops at {clock(preview.end_ms)} wherever it is, so add or remove
                repeats.
              {:else if Math.abs(preview.scale - 1) < 0.015}
                The last block fades out and the bell rings at {clock(preview.end_ms)}.
              {:else}
                Blocks run {Math.round(preview.scale * 100)}% of their length so the bell rings at {clock(preview.end_ms)}.
              {/if}
            </span>
          {:else}
            <span class="fit muted">Each block lets its last song finish, so the end time moves a little.</span>
          {/if}
        </div>

        <button class="btn primary big" disabled={!finishValid || app.starting} onclick={startStack}>
          <Icon name="play" size={16} />
          {app.starting ? "Starting" : "Start the stack"}
        </button>
      </section>
    {/if}
  {/if}
</div>

<style>
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 24px;
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    gap: 12px;
    margin-top: 28px;
    max-width: 1040px;
  }
  .preset {
    display: grid;
    grid-template-columns: auto 1fr;
    grid-template-rows: auto auto;
    column-gap: 16px;
    row-gap: 4px;
    align-items: center;
    padding: 18px 18px 16px;
    border-radius: 12px;
    border: 1px solid var(--line);
    background: var(--panel);
    text-align: left;
  }
  .preset :global(.sig) {
    grid-row: 1 / 3;
  }
  .preset:hover {
    background: var(--select);
    outline: 1px solid rgba(250, 249, 245, 0.7);
    outline-offset: -1px;
  }
  .pname {
    font-weight: 600;
    color: var(--bone);
    align-self: end;
  }
  .pnote {
    color: var(--ash);
    font-size: 12px;
    line-height: 1.4;
    align-self: start;
  }
  .rows {
    list-style: none;
    padding: 0;
    margin: 26px 0 0;
    max-width: 860px;
    border-top: 1px solid var(--line);
  }
  .row {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) auto auto auto;
    align-items: center;
    gap: 16px;
    padding: 12px 6px;
    border-bottom: 1px solid var(--line);
  }
  .what {
    display: flex;
    flex-direction: column;
    text-align: left;
    min-width: 0;
  }
  .name {
    color: var(--bone);
    font-size: 14px;
    font-weight: 500;
  }
  .music {
    color: var(--ash);
    font-size: 12px;
  }
  .what:hover .name {
    text-decoration: underline;
  }
  .total {
    color: var(--ash);
    min-width: 74px;
    text-align: right;
  }
  .stepper,
  .order {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .count {
    min-width: 22px;
    text-align: center;
    color: var(--bone);
    font-weight: 600;
  }
  .none {
    padding: 18px 6px;
    color: var(--ash);
    border-bottom: 1px solid var(--line);
  }
  .adders {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
    max-width: 860px;
  }
  .plan {
    margin-top: 40px;
    max-width: 860px;
  }
  .ends {
    display: flex;
    justify-content: space-between;
    margin-top: 10px;
    color: var(--ash);
    font-size: 12px;
  }
  .finish {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    margin: 28px 0 26px;
    min-height: 34px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .check input {
    accent-color: var(--bone);
    width: 15px;
    height: 15px;
  }
  .time {
    width: 76px;
    text-align: center;
    font-size: 14px;
  }
  .time.bad {
    border-color: var(--danger);
  }
  .fit {
    flex: 1;
    min-width: 240px;
    font-size: 12px;
    line-height: 1.45;
  }
</style>
