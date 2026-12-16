<script lang="ts">
  import { rpc } from "../lib/backend";
  import {
    addToSchedule,
    app,
    buildPlan,
    call,
    clearSchedule,
    editPomo,
    moveEntry,
    pickFor,
    playback,
    secsLeft,
    session,
    setRepeat,
    startSchedule,
  } from "../lib/store.svelte";
  import { clock, countdown, dur, nextClockTime, span } from "../lib/time";
  import type { Preview } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";
  import Timeline from "./Timeline.svelte";

  // One screen, two states: building a schedule, and running it.
  const s = $derived(session());
  const done = $derived(s?.status === "done");
  const cur = $derived(s ? s.phases[s.current] : null);
  const next = $derived(s ? (s.phases[s.current + 1] ?? null) : null);
  const song = $derived(playback()?.item ?? null);
  const songs = $derived((app.snap?.upcoming ?? []).slice(0, 5));

  interface Row {
    index: number;
    id: string;
    name: string;
    description: string;
    focus: number;
    rest: number;
    repeat: number;
  }

  const draftRows = $derived(
    app.draft.entries.flatMap((e, index): Row[] => {
      const p = app.pomos.find((x) => x.id === e.pomo_id);
      if (!p) return [];
      return [{ index, id: p.id, name: p.name, description: p.description, focus: p.focus.secs / 60, rest: p.rest.secs / 60, repeat: e.repeat }];
    }),
  );

  /** Pomos of the running schedule that have not started. */
  const laterRows = $derived.by(() => {
    const rows = new Map<number, Row>();
    for (const p of s?.phases ?? []) {
      if (!cur || p.state !== "upcoming" || (p.entry === cur.entry && p.round === cur.round)) continue;
      let row = rows.get(p.entry);
      if (!row) {
        const description = app.pomos.find((x) => x.id === p.pomo_id)?.description ?? "";
        row = { index: p.entry, id: p.pomo_id, name: p.pomo_name, description, focus: 0, rest: 0, repeat: 0 };
        rows.set(p.entry, row);
      }
      row[p.kind] = p.nominal_ms / 60_000;
      if (p.kind === "focus") row.repeat += 1;
    }
    return [...rows.values()];
  });

  // ---- Building ----

  let preview = $state<Preview | null>(null);
  let useFinish = $state(false);
  let finishText = $state("");
  const finishValid = $derived(!useFinish || nextClockTime(finishText, app.now) != null);
  const finishAt = $derived(useFinish && finishValid ? finishText : null);
  const halfMinute = $derived(Math.floor(app.now / 30_000));
  const planKey = $derived(JSON.stringify([draftRows, finishAt]));

  $effect(() => {
    void planKey;
    void halfMinute;
    if (s || draftRows.length === 0) {
      preview = null;
      return;
    }
    let stale = false;
    rpc<Preview>("session.preview", { plan: buildPlan(finishAt) })
      .then((p) => !stale && (preview = p))
      .catch(() => {});
    return () => (stale = true);
  });

  function toggleFinish() {
    useFinish = !useFinish;
    // Suggest the natural end of the schedule, rounded up to five minutes.
    if (useFinish && !finishText) finishText = clock(Math.ceil((preview?.end_ms ?? app.now + 3_600_000) / 300_000) * 300_000);
  }

  async function runAgain() {
    await call("session.dismiss");
    await startSchedule();
  }
</script>

{#snippet what(r: Row)}
  <Signature focus={Math.round(r.focus)} rest={Math.round(r.rest)} size={24} />
  <span class="what">
    <span class="name truncate">{r.name}</span>
    {#if r.description}<span class="desc truncate">{r.description}</span>{/if}
  </span>
{/snippet}

{#snippet adders()}
  <div class="adders">
    {#each app.pomos as p (p.id)}
      <button class="btn" onclick={() => addToSchedule(p.id)}><Icon name="plus" size={15} />{p.name}</button>
    {/each}
    <button class="btn quiet" onclick={() => editPomo()}>New pomo</button>
    {#if !s && draftRows.length > 0}<button class="btn quiet" onclick={clearSchedule}>Clear</button>{/if}
  </div>
{/snippet}

<div class="page">
  {#if s && done}
    <h1 class="page-title">Schedule complete</h1>
    <p class="lede">
      {span(Math.round((s.ends_at_ms - s.started_at_ms) / 1000))} from {clock(s.started_at_ms)} to {clock(s.ends_at_ms)}, with
      {s.phases.filter((p) => p.kind === "focus" && p.state === "done").length} Focus Blocks.
    </p>
    <div class="tl"><Timeline blocks={s.phases} height={16} /></div>
    <div class="actions">
      <button class="btn primary" onclick={() => call("session.dismiss")}>Done</button>
      <button class="btn" onclick={runAgain}>Run it again</button>
    </div>
  {:else if s && cur}
    <div class="stage">
      <section class="songs">
        <h2>Next songs</h2>
        {#each songs as t}
          <div class="song">
            <Cover src={t.image_url} name={t.album?.name ?? t.name} size={32} />
            <span class="what">
              <span class="truncate">{t.name}</span>
              <span class="desc truncate">{t.artists.map((a) => a.name).join(", ")}</span>
            </span>
            <span class="desc num">{dur(t.duration_ms)}</span>
          </div>
        {/each}
      </section>

      <section class="now {cur.kind}">
        <h1>{cur.kind === "focus" ? "Focus" : "Rest"}</h1>
        <div class="timer" role="timer">{countdown(secsLeft())}</div>
        <p class="track truncate">{song ? `${song.name}, ${song.artists.map((a) => a.name).join(", ")}` : "Nothing playing"}</p>
        <p class="list">
          <span class="truncate">{cur.source.name}</span>
          {#if s.locked}<span title="Focus music is locked while the block runs."><Icon name="lock" size={13} /></span>{/if}
        </p>
        <div class="controls">
          {#if next}
            <button class="btn" onclick={() => call("session.skip")}><Icon name="skip" size={15} />Go to {next.kind}</button>
          {/if}
          {#if !s.anchored}
            <button class="btn" onclick={() => call("session.extend", { ms: 300_000 })}>+5 min</button>
          {/if}
          <button class="btn danger" onclick={() => call("session.stop")}>End</button>
        </div>
      </section>
    </div>

    <div class="tl">
      <Timeline blocks={s.phases} now={app.now} height={24} onpick={(index) => pickFor({ target: "session", side: s.phases[index].kind, index })} />
    </div>

    <ol class="rows">
      {#each laterRows as r (r.index)}
        <li class="row">
          {@render what(r)}
          {#if r.repeat > 1}<span class="num desc">{r.repeat} times</span>{/if}
        </li>
      {/each}
    </ol>
    {@render adders()}
    <p class="ends num">{s.anchored ? "Ends" : "Ends about"} {clock(s.ends_at_ms)}</p>
  {:else}
    <h1 class="page-title">Schedule</h1>
    <ol class="rows">
      {#each draftRows as r (r.index)}
        <li class="row">
          {@render what(r)}
          <span class="desc num">{span((r.focus + r.rest) * 60 * r.repeat)}</span>
          <div class="stepper" title="How many times in a row">
            <button class="icon-btn" onclick={() => setRepeat(r.index, r.repeat - 1)} aria-label="One fewer"><Icon name="minus" size={15} /></button>
            <span class="num count">{r.repeat}</span>
            <button class="icon-btn" onclick={() => setRepeat(r.index, r.repeat + 1)} aria-label="One more"><Icon name="plus" size={15} /></button>
          </div>
          <div class="stepper">
            <button class="icon-btn" disabled={r.index === 0} onclick={() => moveEntry(r.index, -1)} aria-label="Move up"><Icon name="up" size={15} /></button>
            <button class="icon-btn" disabled={r.index === app.draft.entries.length - 1} onclick={() => moveEntry(r.index, 1)} aria-label="Move down"><Icon name="down" size={15} /></button>
            <button class="icon-btn" onclick={() => setRepeat(r.index, 0)} aria-label="Remove from the schedule"><Icon name="x" size={15} /></button>
          </div>
        </li>
      {:else}
        <li class="none">{app.pomos.length ? "Add a pomo to begin." : "Make your first pomo to begin."}</li>
      {/each}
    </ol>
    {@render adders()}

    {#if preview && draftRows.length > 0}
      <div class="tl"><Timeline blocks={preview.blocks} height={24} plan /></div>
      <div class="finish">
        <label class="check">
          <input type="checkbox" checked={useFinish} onchange={toggleFinish} />
          <span>Finish at a set time</span>
        </label>
        {#if useFinish}
          <input class="field time num" class:bad={!finishValid} bind:value={finishText} placeholder="17:00" inputmode="numeric" maxlength="5" aria-label="Finish time, 24 hour" />
          <span class="desc">
            {#if !finishValid}
              Use 24-hour time, like 17:00.
            {:else if !preview.fits}
              {span(preview.nominal_ms / 1000)} of blocks will not fit. The schedule stops at {clock(preview.end_ms)} wherever it is.
            {:else if Math.abs(preview.scale - 1) >= 0.015}
              Blocks run {Math.round(preview.scale * 100)}% of their length to fit.
            {/if}
          </span>
        {/if}
      </div>
      <button class="btn primary big start" disabled={!finishValid || app.starting} onclick={() => startSchedule(finishAt)}>
        <Icon name="play" size={16} />{app.starting ? "Starting" : "Start"}
      </button>
      <p class="ends num">{useFinish ? "Ends" : "Ends about"} {clock(preview.end_ms)}</p>
    {/if}
  {/if}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
  }
  .page > * {
    flex: none;
  }
  h2 {
    font: 500 13px/1 var(--ui);
    color: var(--ash);
    margin-bottom: 10px;
  }
  .stage {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    gap: 40px;
  }
  .song {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 0;
  }
  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .desc {
    color: var(--ash);
    font-size: 12px;
  }
  .now {
    --tone: var(--focus);
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    min-width: 0;
  }
  .now.rest {
    --tone: var(--rest);
  }
  h1:not(.page-title) {
    font: 500 18px/1 var(--ui);
    color: var(--tone);
  }
  .timer {
    font: 500 min(31cqw, 230px) / 1 var(--display);
    font-variant-numeric: lining-nums tabular-nums;
    letter-spacing: -0.03em;
    color: var(--tone);
    margin: 6px 0 10px;
  }
  .track {
    max-width: 100%;
    font-size: 16px;
    color: var(--bone);
  }
  .list {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    margin-top: 3px;
    color: var(--ash);
  }
  .controls,
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 20px;
  }
  .tl {
    margin-top: 34px;
  }
  .rows {
    list-style: none;
    padding: 0;
    margin: 24px 0 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 12px 6px;
    border-bottom: 1px solid var(--line);
  }
  .row :global(.sig) {
    min-width: 34px;
  }
  .name {
    color: var(--bone);
    font-size: 17px;
    font-weight: 500;
  }
  .stepper {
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
    padding: 18px 0;
    color: var(--ash);
  }
  .adders {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }
  .finish {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    margin: 22px 0 18px;
    min-height: 34px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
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
  .start {
    align-self: flex-start;
  }
  .ends {
    margin-top: auto;
    padding-top: 24px;
    align-self: flex-end;
    font-size: 16px;
    color: var(--bone);
  }
</style>
