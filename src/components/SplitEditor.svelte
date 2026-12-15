<script lang="ts">
  import { PRESETS, app, autoName, deleteSplit, landingWindow, pickFor, saveEditor } from "../lib/store.svelte";
  import { dur } from "../lib/time";
  import type { PhaseKind, PlayOrder, Side } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";

  const ed = $derived(app.editor!);
  const split = $derived(ed.split);
  const fMin = $derived(Math.round(split.focus.secs / 60));
  const rMin = $derived(Math.round(split.rest.secs / 60));
  const ready = $derived(!!split.focus.source && (split.rest.secs === 0 || !!split.rest.source));
  const win = $derived(landingWindow(split.focus.secs));

  const sides: { kind: PhaseKind; title: string; hint: string; min: number; max: number }[] = [
    { kind: "focus", title: "Focus", hint: "Music for working. It stays locked while the block runs.", min: 5, max: 180 },
    { kind: "rest", title: "Rest", hint: "Something clearly different, so the change itself tells you to stop.", min: 0, max: 90 },
  ];

  function setMinutes(kind: PhaseKind, value: number, min: number, max: number) {
    if (!Number.isFinite(value)) return;
    split[kind].secs = Math.max(min, Math.min(max, Math.round(value))) * 60;
  }

  function usePreset(p: { focus: number; rest: number }) {
    split.focus.secs = p.focus * 60;
    split.rest.secs = p.rest * 60;
  }

  function setOrder(side: Side, order: PlayOrder) {
    side.order = order;
  }

  function onName(e: Event) {
    ed.split.name = (e.currentTarget as HTMLInputElement).value;
    ed.autoName = ed.split.name.trim() === "";
  }

  function cancel() {
    app.editor = null;
    app.route = { name: "home" };
  }

  async function remove() {
    await deleteSplit(split.id);
    cancel();
  }
</script>

<div class="page">
  <div class="head">
    <Signature focus={fMin} rest={rMin} size={44} />
    <div class="titles">
      <h1 class="page-title">{ed.isNew ? "New split" : "Edit split"}</h1>
      <input
        class="field name"
        value={ed.autoName ? "" : split.name}
        oninput={onName}
        placeholder={autoName(split)}
        aria-label="Name"
        maxlength="60"
      />
    </div>
  </div>

  <div class="presets" role="group" aria-label="Common rhythms">
    {#each PRESETS as p}
      <button class="chip num" aria-pressed={fMin === p.focus && rMin === p.rest} onclick={() => usePreset(p)} title={p.note}>
        {p.focus}/{p.rest}
        <span>{p.name}</span>
      </button>
    {/each}
  </div>

  <div class="sides">
    {#each sides as sd}
      {@const side = split[sd.kind]}
      <section class={sd.kind} class:off={sd.kind === "rest" && rMin === 0}>
        <div class="row1">
          <h2>{sd.title}</h2>
          <div class="mins">
            <button class="icon-btn" onclick={() => setMinutes(sd.kind, side.secs / 60 - 5, sd.min, sd.max)} aria-label="5 minutes less"><Icon name="minus" size={15} /></button>
            <input
              class="field num"
              type="number"
              min={sd.min}
              max={sd.max}
              value={Math.round(side.secs / 60)}
              onchange={(e) => setMinutes(sd.kind, Number(e.currentTarget.value), sd.min, sd.max)}
              aria-label="{sd.title} minutes"
            />
            <button class="icon-btn" onclick={() => setMinutes(sd.kind, side.secs / 60 + 5, sd.min, sd.max)} aria-label="5 minutes more"><Icon name="plus" size={15} /></button>
            <span class="muted">min</span>
          </div>
        </div>
        <p class="hint">{sd.kind === "rest" && rMin === 0 ? "No rest block. Focus blocks run back to back." : sd.hint}</p>

        <button class="slot" class:empty={!side.source} onclick={() => pickFor(sd.kind, "editor", `${sd.title.toLowerCase()} music`)}>
          {#if side.source}
            <Cover src={side.source.image_url} name={side.source.name} size={52} icon={side.source.kind === "liked" ? "heart" : null} round={side.source.kind === "artist"} />
            <span class="smeta">
              <span class="truncate sname">{side.source.name}</span>
              <span class="truncate muted">{side.source.subtitle ?? ""}{side.source.total ? `${side.source.subtitle ? ", " : ""}${side.source.total} songs` : ""}</span>
            </span>
            <span class="change">Change</span>
          {:else}
            <span class="plus"><Icon name="plus" /></span>
            <span class="smeta"><span class="sname">Pick {sd.title.toLowerCase()} music</span><span class="muted">A playlist, album, artist, or Liked Songs</span></span>
          {/if}
        </button>

        <div class="order" role="group" aria-label="Play order">
          <button aria-pressed={side.order === "shuffle"} onclick={() => setOrder(side, "shuffle")}><Icon name="shuffle" size={15} />Shuffle</button>
          <button aria-pressed={side.order === "in_order"} onclick={() => setOrder(side, "in_order")}><Icon name="in_order" size={15} />In order</button>
        </div>
        <p class="hint small">
          {side.order === "shuffle"
            ? "DialedIn may choose the last song so the block ends on time."
            : "Never reordered. Picks up where it stopped last time, and a long last song fades out."}
        </p>
      </section>
    {/each}
  </div>

  <p class="approx">
    Blocks end on a song boundary when they can, so times are approximate. This {fMin} minute focus ends between
    {dur(win[0] * 1000)} and {dur(win[1] * 1000)}, usually a little over.
  </p>

  <div class="actions">
    <button class="btn primary big" disabled={!ready} onclick={saveEditor}>Save split</button>
    <button class="btn big quiet" onclick={cancel}>Cancel</button>
    {#if !ed.isNew}
      <button class="btn big quiet danger del" onclick={remove}><Icon name="trash" size={16} />Delete</button>
    {/if}
  </div>
</div>

<style>
  .page {
    max-width: 980px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 24px;
  }
  .titles {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: 1;
    min-width: 0;
  }
  .name {
    max-width: 420px;
    font-size: 14px;
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 28px;
  }
  .chip {
    display: inline-flex;
    align-items: baseline;
    gap: 8px;
    height: 34px;
    padding: 0 13px;
    border-radius: 8px;
    border: 1px solid var(--line);
    font: 700 15px/34px var(--display);
    color: var(--bone);
  }
  .chip span {
    font: 400 12px/1 var(--ui);
    color: var(--ash);
  }
  .chip:hover {
    background: var(--raise);
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0;
    margin-top: 26px;
    border-top: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  section {
    padding: 22px 28px 24px 0;
  }
  section.rest {
    padding: 22px 0 24px 28px;
    border-left: 1px solid var(--line);
  }
  .row1 {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    font: 500 18px/1 var(--ui);
    color: var(--focus);
  }
  .rest h2 {
    color: var(--rest);
  }
  .mins {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .mins input {
    width: 62px;
    text-align: center;
    font: 700 18px/1 var(--display);
    appearance: textfield;
    -moz-appearance: textfield;
  }
  .mins input::-webkit-outer-spin-button,
  .mins input::-webkit-inner-spin-button {
    -webkit-appearance: none;
    margin: 0;
  }
  .mins .muted {
    margin-left: 4px;
  }
  .hint {
    color: var(--ash);
    margin-top: 6px;
    min-height: 2.9em;
  }
  .hint.small {
    font-size: 12px;
    min-height: 0;
    margin-top: 10px;
  }
  .slot {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 100%;
    padding: 10px;
    margin-top: 10px;
    border-radius: 10px;
    border: 1px solid var(--line-strong);
    text-align: left;
  }
  .slot.empty {
    border-style: dashed;
  }
  .slot:hover {
    background: var(--select);
    border-color: rgba(250, 249, 245, 0.7);
  }
  .plus {
    width: 52px;
    height: 52px;
    border-radius: 4px;
    display: grid;
    place-items: center;
    background: var(--raise);
    color: var(--ash);
    flex: none;
  }
  .smeta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .sname {
    color: var(--bone);
    font-size: 14px;
    font-weight: 500;
  }
  .smeta .muted {
    font-size: 12px;
  }
  .change {
    color: var(--ash);
    padding-right: 6px;
  }
  .order {
    display: inline-flex;
    gap: 4px;
    margin-top: 14px;
    padding: 3px;
    border-radius: 9px;
    background: var(--panel);
  }
  .order button {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 12px;
    border-radius: 7px;
    color: var(--ash);
  }
  .order button[aria-pressed="true"] {
    color: var(--bone);
  }
  .off .slot,
  .off .order,
  .off .hint.small {
    opacity: 0.35;
    pointer-events: none;
  }
  .approx {
    margin-top: 18px;
    color: var(--ash);
    max-width: 78ch;
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 26px;
  }
  .del {
    margin-left: auto;
  }
  @media (max-width: 860px) {
    .sides {
      grid-template-columns: 1fr;
    }
    section.rest {
      padding-left: 0;
      border-left: 0;
      border-top: 1px solid var(--line);
    }
  }
</style>
