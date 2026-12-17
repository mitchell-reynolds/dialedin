<script lang="ts">
  // The main page. Setting a day up and running it share one layout: the time
  // now and the time after it, the pomos as a bar, a list at the left, buttons at
  // the right, and the end of the day in the corner.
  import { rpc } from "../lib/backend";
  import {
    addToDay,
    app,
    buildPlan,
    call,
    dayChanged,
    dayPomos,
    deleteDay,
    editPomo,
    live,
    nameDay,
    pickFor,
    rearrangeDay,
    rearrangeSession,
    saveDay,
    secsLeft,
    session,
    startDay,
  } from "../lib/store.svelte";
  import { clock, countdown, dur, nextClockTime, span } from "../lib/time";
  import type { PhaseKind, PhaseView, Preview } from "../lib/types";
  import Cover from "./Cover.svelte";
  import DayBar, { type Item } from "./DayBar.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";

  const s = $derived(session());
  const run = $derived(live());
  const cur = $derived(run ? run.phases[run.current] : null);
  const next = $derived(run ? run.phases[run.current + 1] : undefined);

  // ---- Running ----

  function left(p: PhaseView): number {
    if (s?.status === "done" || p.state === "upcoming") return 1;
    if (p.state === "done") return 0;
    return Math.max(0, Math.min(1, (p.end_ms - app.now) / Math.max(1, p.end_ms - p.start_ms)));
  }

  const runItems = $derived.by(() => {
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
    const p = s!.phases.filter((p) => p.entry === runItems[at].key)[block];
    pickFor({ target: "session", side: p.kind, index: p.index });
  }

  const focusDone = $derived(s?.phases.filter((p) => p.kind === "focus" && p.state === "done").length ?? 0);

  async function runAgain() {
    await call("session.dismiss");
    await startDay();
  }

  // ---- Setting up ----

  const pomos = $derived(dayPomos());
  let preview = $state<Preview | null>(null);
  const endsValid = $derived(!app.endsAt || nextClockTime(app.endsAt, app.now) != null);
  const halfMinute = $derived(Math.floor(app.now / 30_000));
  const canSave = $derived(app.day.name.trim() !== "" && dayChanged());

  const setupItems = $derived.by((): Item[] => {
    const seen: Record<string, number> = {};
    return pomos.map((p) => ({
      key: `${p.id} ${(seen[p.id] = (seen[p.id] ?? 0) + 1)}`,
      blocks: (["focus", "recharge"] as const)
        .filter((kind) => p[kind].secs > 0)
        .map((kind) => ({ kind, ms: p[kind].secs * 1000, left: 1, music: p[kind].source?.name ?? "" })),
    }));
  });
  const firstTwo = $derived(setupItems.flatMap((i) => i.blocks).slice(0, 2));

  $effect(() => {
    void halfMinute;
    const plan = buildPlan();
    if (s || plan.pomos.length === 0) {
      preview = null;
      return;
    }
    let stale = false;
    rpc<Preview>("session.preview", { plan })
      .then((p) => !stale && (preview = p))
      .catch(() => {});
    return () => (stale = true);
  });

  const note = $derived.by(() => {
    if (!endsValid) return "Use 24-hour time, like 17:00.";
    if (!app.endsAt || !preview) return "";
    if (!preview.fits) return `${span(preview.nominal_ms / 1000)} of pomos will not fit. The day stops at ${clock(preview.end_ms)} wherever it is.`;
    return Math.abs(preview.scale - 1) >= 0.015 ? `Blocks run ${Math.round(preview.scale * 100)}% of their length to fit.` : "";
  });

  const minutes = (ms: number) => Math.round(ms / 60_000);
</script>

{#snippet times(now: string, kind: PhaseKind, then?: { kind: PhaseKind; min: number })}
  <div class="times">
    <div class="figure now {kind}" role="timer">{now}</div>
    {#if then}
      <div class="figure then {then.kind}" role="img" aria-label="Then {then.min} minutes of {then.kind}">{then.min}</div>
    {/if}
  </div>
{/snippet}

{#if s && s.status === "done"}
  <div class="page">
    <h1 class="page-title">Day complete</h1>
    <p class="lede">
      {span(Math.round((s.ends_at_ms - s.started_at_ms) / 1000))} from {clock(s.started_at_ms)} to {clock(s.ends_at_ms)}, with
      {focusDone} Focus {focusDone === 1 ? "Block" : "Blocks"}.
    </p>
    <div class="over"><DayBar items={runItems} /></div>
    <div class="row">
      <button class="btn primary" onclick={() => call("session.dismiss")}>Done</button>
      <button class="btn" onclick={runAgain}>Run it again</button>
    </div>
  </div>
{:else if run && cur}
  <div class="page day">
    {@render times(countdown(secsLeft()), cur.kind, next && { kind: next.kind, min: minutes(next.end_ms - next.start_ms) })}
    <DayBar
      items={runItems}
      hint="Click to change the music, hold to move the pomo, drag it down to delete it"
      onpick={pickBlock}
      onmove={(at, to) => rearrangeSession(Number(runItems[at].key), to)}
      onremove={(at) => rearrangeSession(Number(runItems[at].key), null)}
    />
    <section class="list" aria-label="Queue">
      <h2>Queue</h2>
      {#each app.snap?.upcoming ?? [] as t}
        <div class="entry">
          <Cover src={t.image_url} name={t.album?.name ?? t.name} size={36} />
          <span class="what">
            <span class="name truncate">{t.name}</span>
            <span class="sub truncate">{t.artists.map((a) => a.name).join(", ")}</span>
          </span>
          <span class="sub num">{dur(t.duration_ms)}</span>
        </div>
      {/each}
    </section>
    <div class="row side">
      {#if next}<button class="btn" onclick={() => call("session.skip")}>Go to {next.kind}</button>{/if}
      {#if !run.anchored}<button class="btn" onclick={() => call("session.extend", { ms: 300_000 })}>+5 min</button>{/if}
      <button class="btn" onclick={() => editPomo(undefined, true)}>Add pomo</button>
    </div>
    <div class="end">
      <p class="ends num">Day ends {clock(run.ends_at_ms)}</p>
      <button class="btn" onclick={() => call("session.stop")}>End day now</button>
    </div>
  </div>
{:else}
  <div class="page day">
    {#if firstTwo.length}
      {@const scale = preview?.scale ?? 1}
      {@const [a, b] = firstTwo}
      {@render times(countdown(Math.round((a.ms * scale) / 1000)), a.kind, b && { kind: b.kind, min: minutes(b.ms * scale) })}
      <DayBar
        items={setupItems}
        hint="Click to edit the pomo, hold to move it, drag it down to delete it"
        onpick={(at) => editPomo(pomos[at])}
        onmove={rearrangeDay}
        onremove={(at) => rearrangeDay(at, null)}
      />
    {:else}
      <div class="times"><div class="figure now none">0:00</div></div>
      <div class="blank">{app.pomos.length ? "Click a pomo to add it to your day." : "Make your first pomo to begin."}</div>
    {/if}
    <section class="list" aria-label="Pomos to add">
      <h2>Pomos</h2>
      {#each app.pomos as p (p.id)}
        <button class="entry" onclick={() => addToDay(p)} title="Add to your day">
          <span class="figures"><Signature pomo={p} size={19} /></span>
          <span class="what">
            <span class="name truncate">{p.name}</span>
            {#if p.description}<span class="sub truncate">{p.description}</span>{/if}
          </span>
          <Icon name="plus" size={16} />
        </button>
      {/each}
      <button class="entry" onclick={() => editPomo(undefined, true)}>
        <span class="figures"><Icon name="plus" size={18} /></span>
        <span class="name">New pomo</span>
      </button>
    </section>
    {#if firstTwo.length}
      <form
        class="row side"
        onsubmit={(e) => {
          e.preventDefault();
          if (canSave) void saveDay();
        }}
      >
        <input class="field" value={app.day.name} oninput={(e) => nameDay(e.currentTarget.value)} placeholder="Name this day" aria-label="Name this day" maxlength="40" />
        <button class="btn" disabled={!canSave}>Save day</button>
        {#if app.day.id}
          <button class="icon-btn" type="button" onclick={deleteDay} title="Delete this day" aria-label="Delete this day"><Icon name="trash" size={16} /></button>
        {/if}
      </form>
      <div class="end">
        <label class="ends">
          Day ends
          <input class="field num" class:bad={!endsValid} value={app.endsAt} onchange={(e) => (app.endsAt = e.currentTarget.value.trim())} placeholder={preview ? clock(preview.end_ms) : ""} title="Type a time to end the day then" inputmode="numeric" maxlength="5" aria-label="Day ends, in 24-hour time" />
        </label>
        {#if note}<p class="sub">{note}</p>{/if}
        <!-- It appears where "End day now" was: the second half of a double click there must not start the day again. -->
        <button class="btn primary big" disabled={!endsValid || app.starting} onclick={(e) => e.detail < 2 && startDay()}>{app.starting ? "Starting" : "Start day"}</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .day {
    display: grid;
    grid-template: auto auto auto 1fr / minmax(0, 1fr) auto;
    column-gap: 40px;
    container-type: inline-size;
  }
  .day > :global(.bar),
  .blank,
  .times {
    grid-column: 1 / 3;
  }
  .times {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    line-height: 0.8;
    margin-bottom: 34px;
  }
  .now {
    font-size: min(24cqw, 210px);
  }
  .then {
    font-size: min(13cqw, 112px);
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
  .blank {
    display: grid;
    place-items: center;
    height: 64px;
    border: 1px dashed var(--line-strong);
    border-radius: 10px;
    color: var(--ash);
  }
  .list {
    grid-row: 3 / 5;
    min-height: 180px;
    margin-top: 26px;
    overflow-y: auto;
  }
  h2 {
    font: 500 13px/1 var(--ui);
    color: var(--ash);
    margin-bottom: 8px;
  }
  .entry {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    text-align: left;
  }
  button.entry {
    color: var(--dim);
    border-radius: 8px;
  }
  button.entry:hover {
    background: var(--raise);
    color: var(--bone);
  }
  .figures {
    display: grid;
    place-items: center;
    width: 36px;
    flex: none;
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
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 26px;
  }
  .side {
    justify-content: flex-end;
  }
  .side .field {
    width: 170px;
  }
  .end {
    grid-column: 2;
    align-self: end;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 10px;
    max-width: 320px;
    text-align: right;
  }
  .ends {
    font-size: 16px;
    color: var(--bone);
  }
  .ends .field {
    width: 74px;
    margin-left: 8px;
    text-align: center;
  }
  .ends .field::placeholder {
    color: var(--text);
  }
  .bad {
    border-color: var(--danger);
  }
  .over {
    margin-top: 30px;
  }
  /* A narrow window, or a large zoom: one column, with the list last. */
  @container (max-width: 560px) {
    .side,
    .end,
    .list {
      grid-column: 1 / 3;
    }
    .end {
      justify-self: end;
      margin-top: 22px;
    }
    .list {
      grid-row: 5;
      overflow: visible;
    }
  }
</style>
