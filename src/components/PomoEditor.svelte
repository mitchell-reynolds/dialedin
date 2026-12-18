<script lang="ts">
  import { MAX_SAVED, SILENCE, addToSession, app, closeEditor, deletePomo, live, pickFor, refOf, saveEditor, updateSettings } from "../lib/store.svelte";
  import type { PhaseKind, Pomo, Preset, Source } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";

  const ed = $derived(app.editor!);
  const pomo = $derived(ed.pomo);
  const focusMin = $derived(Math.round(pomo.focus.secs / 60));
  const rechargeMin = $derived(Math.round(pomo.recharge.secs / 60));
  const ready = $derived(!!pomo.focus.source && (pomo.recharge.secs === 0 || !!pomo.recharge.source));
  const presets = $derived(app.status?.settings.presets ?? []);

  const LIMITS = { focus: [5, 180], recharge: [0, 90] } as const;
  const sides: { kind: PhaseKind; title: string; sound: string }[] = [
    { kind: "focus", title: "Focus Block", sound: "Focus music" },
    { kind: "recharge", title: "Recharge Block", sound: "Recharge sounds" },
  ];

  function clampMin(kind: PhaseKind, value: number) {
    const [min, max] = LIMITS[kind];
    return Math.max(min, Math.min(max, Math.round(value) || 0));
  }

  function setMinutes(kind: PhaseKind, value: number) {
    pomo[kind].secs = clampMin(kind, value) * 60;
  }

  function usePreset(p: Preset) {
    setMinutes("focus", p.focus_min);
    setMinutes("recharge", p.recharge_min);
  }

  const silent = $derived(pomo.recharge.source?.kind === "silence");
  /** What the Recharge Block played before Silence, to put back when Silence is turned off. */
  let before: Source | null = null;

  function toggleSilence() {
    const side = pomo.recharge;
    if (silent) {
      side.source = before;
    } else {
      before = side.source ? $state.snapshot(side.source) : null;
      side.source = { ...SILENCE };
    }
  }

  // Right-click on a preset opens it for changes.
  let changing = $state<{ index: number; preset: Preset } | null>(null);

  function change(e: MouseEvent, index: number) {
    e.preventDefault();
    changing = { index, preset: { ...$state.snapshot(presets[index]) } };
  }

  function savePreset(e: SubmitEvent) {
    e.preventDefault();
    if (!changing) return;
    const { index, preset } = changing;
    const saved: Preset = {
      name: preset.name.trim() || presets[index].name,
      focus_min: clampMin("focus", preset.focus_min),
      recharge_min: clampMin("recharge", preset.recharge_min),
    };
    void updateSettings({ presets: presets.map((p, i) => (i === index ? saved : $state.snapshot(p))) });
    changing = null;
  }

  async function addSaved(p: Pomo) {
    closeEditor();
    await addToSession(refOf.pomo(p));
  }

  async function remove() {
    await deletePomo(pomo.id);
    closeEditor();
  }
</script>

<div class="page">
  {#if ed.into === "session" && live() && app.pomos.length > 0}
    <p class="muted">Add one of your pomos, or make a new one.</p>
    <div class="saved">
      {#each app.pomos as p (p.id)}
        <button class="btn" onclick={() => addSaved(p)}><Signature pomo={p} size={16} inline />{p.name}</button>
      {/each}
    </div>
  {/if}
  {#if !pomo.id && app.pomos.length >= MAX_SAVED}
    <p class="lede">You can keep up to {MAX_SAVED} pomos. Delete one to make a new one.</p>
    <div class="actions"><button class="btn big" onclick={closeEditor}>Back</button></div>
  {:else}
  <div class="head">
    <Signature {pomo} size={52} />
    <div class="titles">
      <input class="title" bind:value={pomo.name} placeholder="New pomo" aria-label="Name" maxlength="60" />
      <input class="about" bind:value={pomo.description} placeholder="Description (optional)" aria-label="Description" maxlength="140" />
    </div>
  </div>

  <div class="presets" role="group" aria-label="Presets">
    {#each presets as p, i}
      <button
        class="chip"
        aria-pressed={focusMin === p.focus_min && rechargeMin === p.recharge_min}
        title="Right-click to change"
        onclick={() => usePreset(p)}
        oncontextmenu={(e) => change(e, i)}
      >
        {p.name} <span class="figure">{p.focus_min}/{p.recharge_min}</span>
      </button>
    {/each}
  </div>
  {#if changing}
    <form class="change" onsubmit={savePreset}>
      <input class="field" bind:value={changing.preset.name} aria-label="Preset name" maxlength="30" />
      <input class="field num" type="number" bind:value={changing.preset.focus_min} aria-label="Preset focus minutes" />
      <input class="field num" type="number" bind:value={changing.preset.recharge_min} aria-label="Preset recharge minutes" />
      <button class="btn">Save preset</button>
      <button class="btn quiet" type="button" onclick={() => (changing = null)}>Cancel</button>
    </form>
  {/if}

  <div class="sides">
    {#each sides as { kind, title, sound }}
      {@const side = pomo[kind]}
      {@const music = side.source?.kind === "silence" ? null : side.source}
      <section class={kind} class:off={kind === "recharge" && rechargeMin === 0}>
        <div class="row1">
          <h2>{title}</h2>
          <div class="mins">
            <button class="icon-btn" onclick={() => setMinutes(kind, side.secs / 60 - 5)} aria-label="5 minutes less"><Icon name="minus" size={15} /></button>
            <input
              class="field figure"
              type="number"
              min={LIMITS[kind][0]}
              max={LIMITS[kind][1]}
              value={Math.round(side.secs / 60)}
              onchange={(e) => {
                setMinutes(kind, Number(e.currentTarget.value));
                e.currentTarget.value = String(side.secs / 60);
              }}
              aria-label="{title} minutes"
            />
            <button class="icon-btn" onclick={() => setMinutes(kind, side.secs / 60 + 5)} aria-label="5 minutes more"><Icon name="plus" size={15} /></button>
            <span class="muted">min</span>
          </div>
        </div>

        <div class="sound">
          <button class="slot" class:empty={!music} onclick={() => pickFor({ target: "editor", side: kind })}>
            {#if music}
              <Cover src={music.image_url} name={music.name} size={52} icon={music.kind === "liked" ? "heart" : null} round={music.kind === "artist"} />
              <span class="truncate sname">{music.name}</span>
              <span class="muted">Change</span>
            {:else}
              <span class="plus"><Icon name="plus" /></span>
              <span class="sname">{sound}</span>
            {/if}
          </button>
          {#if kind === "recharge"}
            <button class="silence" aria-pressed={silent} onclick={toggleSilence}><Icon name="silence" size={18} />Silence</button>
          {/if}
        </div>

        <div class="order" class:idle={kind === "recharge" && silent} role="group" aria-label="Play order">
          <button aria-pressed={side.order === "shuffle"} onclick={() => (side.order = "shuffle")}><Icon name="shuffle" size={15} />Shuffle</button>
          <button aria-pressed={side.order === "in_order"} onclick={() => (side.order = "in_order")}><Icon name="in_order" size={15} />In order</button>
        </div>
      </section>
    {/each}
  </div>

  <div class="actions">
    <button class="btn primary big" disabled={!ready} onclick={saveEditor}>Save pomo</button>
    <button class="btn big quiet" onclick={closeEditor}>Cancel</button>
    {#if pomo.id}
      <button class="btn big quiet danger del" onclick={remove}><Icon name="trash" size={16} />Delete</button>
    {/if}
  </div>
  {/if}
</div>

<style>
  .page {
    max-width: 980px;
  }
  .saved {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 10px 0 30px;
    padding-bottom: 30px;
    border-bottom: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 24px;
  }
  .titles {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .titles input {
    border: 0;
    border-bottom: 1px solid transparent;
    background: none;
    outline: none;
    padding: 2px 0;
    user-select: text;
    -webkit-user-select: text;
  }
  .titles input:focus {
    border-color: var(--line-strong);
  }
  .titles input::placeholder {
    color: var(--dim);
  }
  .title {
    font: 500 32px/1.2 var(--ui);
    letter-spacing: -0.01em;
    color: var(--bone);
  }
  .about {
    font-size: 14px;
    color: var(--ash);
  }
  .presets,
  .change {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 26px;
  }
  .change {
    margin-top: 10px;
  }
  .change .num {
    width: 72px;
    text-align: center;
  }
  .chip {
    height: 34px;
    padding: 0 13px;
    border-radius: 8px;
    border: 1px solid var(--line);
    color: var(--bone);
  }
  .chip span {
    margin-left: 6px;
    font-size: 17px;
  }
  .chip:hover {
    background: var(--raise);
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    margin-top: 26px;
    border-top: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  section {
    padding: 22px 22px 24px 0;
  }
  section.recharge {
    padding: 22px 0 24px 22px;
    border-left: 1px solid var(--line);
  }
  .row1 {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    font: 500 18px/1 var(--ui);
    white-space: nowrap;
    color: var(--focus);
  }
  .recharge h2 {
    color: var(--recharge);
  }
  .mins {
    display: flex;
    align-items: center;
  }
  .mins input {
    width: 58px;
    text-align: center;
    font-size: 21px;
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
  .sound {
    display: flex;
    gap: 8px;
    margin-top: 18px;
  }
  .slot {
    display: flex;
    align-items: center;
    gap: 14px;
    flex: 1;
    min-width: 0;
    padding: 10px 16px 10px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-strong);
    text-align: left;
  }
  .slot.empty {
    border-style: dashed;
  }
  .silence {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: 92px;
    flex: none;
    border-radius: 10px;
    border: 1px solid var(--line-strong);
    color: var(--ash);
  }
  .silence[aria-pressed="true"] {
    color: var(--bone);
  }
  .slot:hover,
  .silence:hover {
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
  .sname {
    flex: 1;
    color: var(--bone);
    font-size: 14px;
    font-weight: 500;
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
  .off .sound,
  .off .order,
  .order.idle {
    opacity: 0.35;
    pointer-events: none;
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 26px;
  }
  .del {
    margin-left: auto;
  }
  @media (max-width: 900px) {
    .sides {
      grid-template-columns: minmax(0, 1fr);
    }
    section,
    section.recharge {
      padding: 22px 0 24px;
      border-left: 0;
    }
    section.recharge {
      border-top: 1px solid var(--line);
    }
  }
</style>
