<script lang="ts">
  // Putting pomos together, on the Session page before a session starts and on
  // a saved schedule's own page. Both are this one page, in the layout of the
  // running session: the first block and the one after it, the pomos as a bar,
  // schedules and pomos to add at the left, the name at the right, and the
  // start in the corner. Pomos and schedules dragged in from the sidebar land
  // at the end.
  import { rpc } from "../lib/backend";
  import { dropzone } from "../lib/carry.svelte";
  import {
    addTo,
    app,
    clearDraft,
    deleteSchedule,
    draftChanged,
    editPomo,
    planOf,
    pomosOf,
    rearrange,
    refOf,
    rename,
    saveDraft,
    scheduleNamed,
    settleName,
    start,
    type Setup,
  } from "../lib/store.svelte";
  import { clock, countdown, nextClockTime, span } from "../lib/time";
  import type { Pomo, Preview, Schedule } from "../lib/types";
  import Icon from "./Icon.svelte";
  import PomoBar, { type Item } from "./PomoBar.svelte";
  import Row from "./Row.svelte";
  import Shape from "./Shape.svelte";
  import Signature from "./Signature.svelte";
  import StartSchedule from "./StartSchedule.svelte";
  import Times from "./Times.svelte";

  let { setup }: { setup: Setup } = $props();

  const isSession = $derived(setup.kind === "session");
  const pomos = $derived(pomosOf(setup.schedule));
  let preview = $state<Preview | null>(null);
  const endsValid = $derived(!setup.endsAt || nextClockTime(setup.endsAt, app.now) != null);
  const halfMinute = $derived(Math.floor(app.now / 30_000));
  // On the Session page the name decides what saving does: a new name makes a
  // new schedule, the name of a saved one updates that one.
  const canSave = $derived(setup.schedule.name.trim() !== "" && draftChanged());
  const updates = $derived(isSession && !!scheduleNamed(setup.schedule.name));

  const items = $derived.by((): Item[] => {
    const seen: Record<string, number> = {};
    return pomos.map((p) => ({
      key: `${p.id} ${(seen[p.id] = (seen[p.id] ?? 0) + 1)}`,
      blocks: (["focus", "recharge"] as const)
        .filter((kind) => p[kind].secs > 0)
        .map((kind) => ({ kind, ms: p[kind].secs * 1000, left: 1, music: p[kind].source?.name ?? "" })),
    }));
  });
  const firstTwo = $derived(items.flatMap((i) => i.blocks).slice(0, 2));

  $effect(() => {
    // Again every half minute: an ending time leaves less room as time passes.
    const plan = planOf(setup, halfMinute * 30_000);
    if (plan.pomos.length === 0) {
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
    if (!setup.endsAt || !preview) return "";
    if (!preview.fits) return `${span(preview.nominal_ms / 1000)} of pomos will not fit. The session stops at ${clock(preview.end_ms)} wherever it is.`;
    return Math.abs(preview.scale - 1) >= 0.015 ? `Blocks run ${Math.round(preview.scale * 100)}% of their length to fit.` : "";
  });

  const minutes = (ms: number) => Math.round(ms / 60_000);

  // The newest few to click on. The sidebar has them all.
  const FEW = 3;
  const schedules = $derived(app.schedules.filter((s) => s.id !== (isSession ? "" : setup.schedule.id)));
  let all = $state({ schedules: false, pomos: false });
  const few = <T,>(list: T[], open: boolean) => (open ? list : list.slice(0, FEW));

  function about(s: Schedule): string {
    const ps = pomosOf(s);
    const secs = ps.reduce((sum, p) => sum + p.focus.secs + p.recharge.secs, 0);
    return ps.length ? `${ps.length} ${ps.length === 1 ? "pomo" : "pomos"}, ${span(secs)}` : "No pomos";
  }

  const music = (p: Pomo) => p.description || [p.focus.source?.name, p.recharge.source?.name].filter(Boolean).join(" / ");
  const into = $derived(isSession ? "this session" : "this schedule");
</script>

<div class="page board" use:dropzone={(ref) => addTo(setup, ref)}>
  {#if firstTwo.length}
    {@const scale = preview?.scale ?? 1}
    {@const [a, b] = firstTwo}
    <Times now={countdown(Math.round((a.ms * scale) / 1000))} kind={a.kind} then={b && { kind: b.kind, min: minutes(b.ms * scale) }} />
    <PomoBar
      {items}
      label={isSession ? "Session" : "Schedule"}
      hint="Click to edit the pomo, hold to move it, drag it down to delete it"
      onpick={(at) => editPomo(pomos[at])}
      onmove={(at, to) => rearrange(setup, at, to)}
      onremove={(at) => rearrange(setup, at, null)}
    />
  {:else}
    <Times now="0:00" />
    <div class="blank">
      {#if app.pomos.length === 0}
        Make your first pomo to begin.
      {:else}
        Click {isSession && schedules.length ? "a schedule or a pomo" : "a pomo"} to add it, or drag one here.
      {/if}
    </div>
  {/if}

  <section class="board-list lists" aria-label="Add to {into}">
    {#if schedules.length}
      <div>
        <h2>Add a schedule</h2>
        {#each few(schedules, all.schedules) as s (s.id)}
          <Row name={s.name} sub={about(s)} title="Add its pomos to {into}" onclick={() => addTo(setup, refOf.schedule(s))} carried={refOf.schedule(s)}>
            {#snippet lead()}<Shape pomos={pomosOf(s)} width={44} />{/snippet}
            {#snippet end()}<Icon name="plus" size={16} />{/snippet}
          </Row>
        {/each}
        {#if schedules.length > FEW}
          <button class="more" onclick={() => (all.schedules = !all.schedules)}>{all.schedules ? "Show fewer" : `Show all ${schedules.length}`}</button>
        {/if}
      </div>
    {/if}
    <div>
      <h2>Add a pomo</h2>
      {#each few(app.pomos, all.pomos) as p (p.id)}
        <Row name={p.name} sub={music(p)} title="Add it to {into}" onclick={() => addTo(setup, refOf.pomo(p))} carried={refOf.pomo(p)}>
          {#snippet lead()}<Signature pomo={p} size={19} />{/snippet}
          {#snippet end()}<Icon name="plus" size={16} />{/snippet}
        </Row>
      {/each}
      <Row name="New pomo" onclick={() => editPomo(undefined, setup.kind)}>
        {#snippet lead()}<Icon name="plus" size={18} />{/snippet}
      </Row>
      {#if app.pomos.length > FEW}
        <button class="more" onclick={() => (all.pomos = !all.pomos)}>{all.pomos ? "Show fewer" : `Show all ${app.pomos.length}`}</button>
      {/if}
    </div>
  </section>

  {#if !isSession || firstTwo.length}
    <form
      class="board-side"
      onsubmit={(e) => {
        e.preventDefault();
        if (isSession && canSave) void saveDraft();
      }}
    >
      <input
        class="field"
        value={setup.schedule.name}
        oninput={(e) => rename(setup, e.currentTarget.value)}
        onblur={() => settleName(setup)}
        placeholder="Name this schedule"
        aria-label="Schedule name"
        maxlength="40"
      />
      {#if isSession}
        <button class="btn" disabled={!canSave} title={updates ? "Save these pomos over the schedule with this name" : "Save these pomos as a new schedule"}>
          {updates ? "Update schedule" : "Save schedule"}
        </button>
        <button class="icon-btn" type="button" onclick={clearDraft} title="Clear the session" aria-label="Clear the session"><Icon name="x" size={16} /></button>
      {:else}
        <button class="icon-btn" type="button" onclick={() => deleteSchedule(setup.schedule.id)} title="Delete this schedule" aria-label="Delete this schedule"><Icon name="trash" size={16} /></button>
      {/if}
    </form>
  {/if}

  {#if firstTwo.length}
    <div class="board-end">
      <label class="ends">
        Ends
        <input
          class="field num"
          class:bad={!endsValid}
          value={setup.endsAt}
          onchange={(e) => (setup.endsAt = e.currentTarget.value.trim())}
          placeholder={preview ? clock(preview.end_ms) : ""}
          title="Type a time to end the session then"
          inputmode="numeric"
          maxlength="5"
          aria-label="Ends, in 24-hour time"
        />
      </label>
      {#if note}<p class="sub">{note}</p>{/if}
      {#if isSession}
        <!-- It appears where "End session" was: the second half of a double click there must not start it again. -->
        <button class="btn primary big" disabled={!endsValid || app.starting} onclick={(e) => e.detail < 2 && start(setup)}>{app.starting ? "Starting" : "Start session"}</button>
      {:else}
        <StartSchedule {setup} big disabled={!endsValid} />
      {/if}
    </div>
  {/if}
</div>

<style>
  .blank {
    display: grid;
    place-items: center;
    height: 64px;
    border: 1px dashed var(--line-strong);
    border-radius: 10px;
    color: var(--ash);
  }
  /* Schedules and pomos side by side when there is room. */
  .lists {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    align-content: start;
    gap: 18px 24px;
  }
  .more {
    height: 28px;
    padding: 0 10px;
    color: var(--ash);
    font-size: 12px;
  }
  .more:hover {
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
</style>
