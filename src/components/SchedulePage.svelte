<script lang="ts">
  // A schedule's page, in the layout of the Session page: the first block and
  // the one after it, and the pomos as a bar. A schedule being made, or a
  // saved one being changed, takes pomos: dragged in from the sidebar, or
  // chosen at the plus. A saved schedule is shown as it is, with its start.
  import { rpc } from "../lib/backend";
  import { dropzone } from "../lib/carry.svelte";
  import { addPomoMenu, addTo, app, changing, deleteSchedule, editPomo, editSchedule, planOf, pomosOf, rearrange, refOf, saveSchedule, setEndsAt } from "../lib/store.svelte";
  import { clock, countdown, minutes, nextClockTime, span } from "../lib/time";
  import type { Preview } from "../lib/types";
  import PomoBar, { type Item } from "./PomoBar.svelte";
  import StartSchedule from "./StartSchedule.svelte";
  import Times from "./Times.svelte";

  let { id }: { id: string } = $props();

  const saved = $derived(app.schedules.find((s) => s.id === id) ?? null);
  /** The pomos that change here, if any do. */
  const draft = $derived(changing(id));
  const shown = $derived(draft ?? saved);
  const pomos = $derived(shown ? pomosOf(shown) : []);
  const changed = $derived(!!draft && !!saved && draft.pomos.join() !== saved.pomos.join());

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
  const total = $derived(pomos.reduce((secs, p) => secs + p.focus.secs + p.recharge.secs, 0));

  // ---- The name, asked for when the schedule is saved ----

  let name = $state<string | null>(null);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (draft && name?.trim() && (await saveSchedule(draft, name))) name = null;
  }

  function stopChanging() {
    name = null;
    editSchedule(null);
  }

  // ---- The ending time of a saved schedule ----

  const endsAt = $derived(saved?.ends_at ?? null);
  /** What is in the field while it is no time of day. */
  let typed = $state<string | null>(null);
  /** How the pomos would run to an ending time, and which time that was worked out for. */
  let preview = $state<(Preview & { ends_at: string }) | null>(null);
  const halfMinute = $derived(Math.floor(app.now / 30_000));

  $effect(() => {
    // Again every half minute: an ending time leaves less room as time passes.
    const ends_at = endsAt;
    if (!shown || !ends_at || pomos.length === 0) {
      preview = null;
      return;
    }
    const plan = planOf({ ...shown, ends_at }, halfMinute * 30_000);
    let stale = false;
    rpc<Preview>("session.preview", { plan })
      .then((p) => !stale && (preview = { ...p, ends_at }))
      .catch(() => {});
    return () => (stale = true);
  });

  function toggleEnd(on: boolean) {
    typed = null;
    // It starts at the time the pomos would end by themselves.
    void setEndsAt(id, on ? clock(app.now + total * 1000) : null);
  }

  function typeEnd(text: string) {
    const time = nextClockTime(text, app.now);
    typed = time == null ? text : null;
    if (time != null) void setEndsAt(id, clock(time));
  }

  const note = $derived.by(() => {
    if (typed != null) return "Use 24-hour time, like 17:00.";
    // For a moment after the time changes, the preview is still of the old one.
    if (!endsAt || !preview || preview.ends_at !== endsAt) return "";
    if (!preview.fits) return `${span(preview.nominal_ms / 1000)} of pomos will not fit. The session stops at ${endsAt} wherever it is.`;
    const percent = Math.round(preview.scale * 100);
    const early = (nextClockTime(endsAt, preview.start_ms) ?? 0) - preview.end_ms;
    if (early >= 60_000) return `${percent === 100 ? "These pomos end" : `At ${percent}% of their length, these pomos end`} at ${clock(preview.end_ms)}, before ${endsAt}.`;
    return Math.abs(preview.scale - 1) >= 0.015 ? `Blocks run ${percent}% of their length to fit.` : "";
  });
</script>

{#if shown}
  <div class="page board" use:dropzone={draft ? (ref) => addTo(draft, ref) : null}>
    {#if firstTwo.length}
      {@const scale = preview?.scale ?? 1}
      {@const [a, b] = firstTwo}
      <Times now={countdown(Math.round((a.ms * scale) / 1000))} kind={a.kind} then={b && { kind: b.kind, min: minutes(b.ms * scale) }} />
    {:else}
      <Times now="0:00" then={{ kind: "recharge", min: 0 }} />
    {/if}
    <PomoBar
      {items}
      label="Schedule"
      hint={draft ? "Click to edit the pomo, hold to move it, drag it down to delete it" : ""}
      blank={!draft ? "" : app.pomos.length ? "Click or drag a pomo here" : "Make your first pomo to begin."}
      onpick={draft ? (at) => editPomo(pomos[at]) : undefined}
      onmove={draft ? (at, to) => rearrange(draft, at, to) : undefined}
      onremove={draft ? (at) => rearrange(draft, at, null) : undefined}
      onadd={draft ? (box) => addPomoMenu(box, (p) => addTo(draft, refOf.pomo(p))) : undefined}
    />

    <div class="about">
      <h1 class="truncate">{saved?.name ?? "New schedule"}</h1>
      {#if pomos.length}<span class="sub num">{pomos.length} {pomos.length === 1 ? "pomo" : "pomos"}, {span(total)}</span>{/if}
    </div>

    <div class="foot">
      {#if name != null}
        <form class="group" class:end={!saved} onsubmit={save}>
          <!-- svelte-ignore a11y_autofocus -->
          <input class="field name" bind:value={name} placeholder="Name this schedule" aria-label="Schedule name" maxlength="40" autofocus />
          <button class="btn primary" disabled={!name.trim()}>Save</button>
          <button class="btn quiet" type="button" onclick={() => (name = null)}>Cancel</button>
        </form>
      {:else if !saved}
        <span class="group end"><button class="btn primary big" disabled={pomos.length === 0} onclick={() => (name = "")}>Save schedule</button></span>
      {:else if draft}
        <span class="group">
          <button class="btn" onclick={stopChanging}>Cancel</button>
          <button class="btn" disabled={pomos.length === 0} onclick={() => (name = saved.name)}>Save</button>
          <button class="btn quiet danger" onclick={() => deleteSchedule(id)}>Delete</button>
        </span>
      {:else}
        <span class="group"><button class="btn" onclick={() => editSchedule(saved)}>Edit</button></span>
      {/if}

      {#if saved}
        <span class="group end">
          <label class="ends">
            <input type="checkbox" checked={endsAt != null} disabled={changed} onchange={(e) => toggleEnd(e.currentTarget.checked)} />
            End at a set time
          </label>
          {#if endsAt != null}
            <input
              class="field num time"
              class:bad={typed != null}
              value={typed ?? endsAt}
              onchange={(e) => typeEnd(e.currentTarget.value)}
              disabled={changed}
              inputmode="numeric"
              maxlength="5"
              aria-label="Ending time, in 24-hour time"
            />
          {/if}
          <StartSchedule schedule={saved} primary disabled={changed || pomos.length === 0 || typed != null} />
        </span>
        {#if note}<p class="sub note">{note}</p>{/if}
      {/if}
    </div>
  </div>
{/if}

<style>
  .about {
    grid-column: 1 / 3;
    display: flex;
    align-items: baseline;
    gap: 12px;
    margin-top: 22px;
    min-width: 0;
  }
  h1 {
    font: 500 16px/1.3 var(--ui);
    color: var(--bone);
  }
  .sub {
    color: var(--ash);
    font-size: 12px;
    flex: none;
  }
  /* The buttons stay where they are from one mode to the next: what changes the
     schedule at the left, its ending time and its start at the right. */
  .foot {
    grid-column: 1 / 3;
    grid-row: 4;
    align-self: end;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px 24px;
    margin-top: 26px;
  }
  .group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .group.end {
    margin-left: auto;
    gap: 12px;
  }
  .name {
    width: 200px;
  }
  .ends {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .ends input {
    width: 16px;
    height: 16px;
    accent-color: var(--bone);
  }
  .time {
    width: 68px;
    text-align: center;
  }
  .bad {
    border-color: var(--danger);
  }
  .note {
    flex-basis: 100%;
    text-align: right;
  }
</style>
