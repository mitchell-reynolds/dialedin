<script lang="ts">
  import { app, call, pickFor, session, startStack, toast, togglePlay } from "../lib/store.svelte";
  import { clock, countdown, dur, span } from "../lib/time";
  import type { PhaseView, Track } from "../lib/types";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";
  import Timeline from "./Timeline.svelte";

  const s = $derived(session()!);
  const done = $derived(s.status === "done");
  const cur = $derived(s.phases[Math.min(s.current, s.phases.length - 1)]);
  const last = $derived(s.current === s.phases.length - 1);
  const paused = $derived(s.status === "paused");
  // While paused the countdown holds still.
  const ref = $derived(paused && s.paused_since_ms ? s.paused_since_ms : app.now);
  const endAt = $derived(last ? s.ends_at_ms : s.target_ms);
  const remaining = $derived(endAt - ref);
  const parts = $derived(countdown(Math.abs(remaining)));
  const over = $derived(remaining < -999 && !last);
  const upcoming = $derived((app.snap?.upcoming ?? []).slice(0, 6));
  const coming = $derived(s.phases.slice(s.current + 1, s.current + 3));

  function minutesOf(kind: "focus" | "rest") {
    const p = s.phases.find((x) => x.entry === cur.entry && x.round === cur.round && x.kind === kind);
    return p ? Math.round(p.nominal_ms / 60000) : 0;
  }

  const word = $derived(
    done ? "Done" : paused ? "Paused" : s.status === "wind_down" ? "Winding down" : cur.kind === "focus" ? "Focus" : "Rest",
  );

  const landingTrack = $derived.by((): Track | null => {
    const uri = s.landing.track_uri;
    if (!uri) return null;
    return (app.snap?.upcoming ?? []).find((t) => t.uri === uri) ?? null;
  });

  const landingText = $derived.by(() => {
    const at = s.landing.at_ms ? clock(s.landing.at_ms) : clock(s.target_ms);
    const nextWord = coming[0]?.kind === "focus" ? "Focus" : "Rest";
    switch (s.landing.mode) {
      case "track_end":
        return `${nextWord} starts when this song ends, at ${at}.`;
      case "after_next":
        return `${nextWord} starts after the next song, at ${at}.`;
      case "landing":
        return landingTrack
          ? `One more song, "${landingTrack.name}", then ${nextWord.toLowerCase()} at ${at}.`
          : `One more song, then ${nextWord.toLowerCase()} at ${at}.`;
      case "cut":
        return `This piece runs long, so it fades into ${nextWord.toLowerCase()} at ${at}.`;
      case "final":
        return s.status === "wind_down"
          ? `The music is fading. The bell rings at ${clock(s.ends_at_ms)}.`
          : `The music fades out and the bell rings at ${clock(s.ends_at_ms)}.`;
      default:
        return `${nextWord} starts around ${clock(s.target_ms)}, when a song ends.`;
    }
  });

  // Index in `upcoming` after which the block ends, or -1 for "after this song".
  const landAfter = $derived.by(() => {
    if (last || done) return null;
    if (s.landing.mode === "track_end" || s.landing.mode === "cut") return -1;
    if (s.landing.mode === "after_next") return 0;
    if (s.landing.mode === "landing") {
      const i = upcoming.findIndex((t) => t.uri === s.landing.track_uri);
      return i === 0 ? 0 : null;
    }
    return null;
  });

  function label(p: PhaseView) {
    return `${p.kind === "focus" ? "focus" : "rest"} music for ${p.split_name}`;
  }

  const total = $derived(s.phases.length ? s.phases[s.phases.length - 1].end_ms - s.started_at_ms : 0);

  // Adding more splits to the end of the running stack.
  let adding = $state(false);
  async function append(id: string) {
    const split = app.splits.find((x) => x.id === id);
    if (!split) return;
    adding = false;
    if ((await call("session.append", { entries: [{ split: $state.snapshot(split), repeat: 1 }] })) !== undefined) {
      toast("info", `Added "${split.name}" to the end of the stack.`);
    }
  }
</script>

<div class="page" class:rest={cur.kind === "rest" && !done}>
  {#if done}
    <div class="done">
      <h1 class="word">Stack complete</h1>
      <p class="lede">
        {span(Math.round(total / 1000))} from {clock(s.started_at_ms)} to {clock(s.ends_at_ms)}, {s.phases.filter((p) => p.kind === "focus" && p.state === "done").length}
        focus blocks.
      </p>
      <div class="tl"><Timeline blocks={s.phases} height={16} /></div>
      <div class="actions">
        <button class="btn primary" onclick={() => call("session.dismiss")}>Done</button>
        <button class="btn" onclick={async () => { await call("session.dismiss"); await startStack(); }}>Run it again</button>
      </div>
    </div>
  {:else}
    <div class="top">
      <h1 class="word">{word}</h1>
      <span class="ends muted">{s.anchored ? "Stack ends" : "Stack ends about"} {clock(s.ends_at_ms)}</span>
    </div>

    <div class="hero">
      <Signature focus={minutesOf("focus")} rest={minutesOf("rest")} active={cur.kind} size={54} />
      <div class="count" class:over aria-live="off">
        {#if over}<span class="plus">+</span>{/if}<span class="mm">{parts[0]}</span><span class="colon">:</span><span class="ss">{parts[1]}</span>
      </div>
    </div>
    <p class="landing">{over ? `Letting the song finish. ${landingText}` : landingText}</p>

    <div class="source">
      <Cover src={cur.source.image_url} name={cur.source.name} size={44} icon={cur.source.kind === "liked" ? "heart" : null} round={cur.source.kind === "artist"} />
      <div class="sname">
        <span class="truncate">{cur.source.name}</span>
        <span class="muted">{cur.order === "shuffle" ? "Shuffled" : "In order"}, {cur.split_name}</span>
      </div>
      {#if s.locked}
        <span class="locked" title="During focus you can skip and queue songs, but not switch music."><Icon name="lock" size={15} /> Locked for this block</span>
      {:else}
        <button class="btn" onclick={() => pickFor("rest", "session", label(cur))}>Change music</button>
      {/if}
    </div>

    <div class="controls">
      <button class="btn primary" onclick={togglePlay}>
        <Icon name={paused ? "play" : "pause"} size={15} />{paused ? "Resume" : "Pause"}
      </button>
      <button class="btn" onclick={() => call("session.skip")}>
        <Icon name="skip" size={15} />{last ? "End now" : coming[0]?.kind === "rest" ? "Go to rest" : "Go to focus"}
      </button>
      {#if !s.anchored}
        <button class="btn" onclick={() => call("session.extend", { ms: 300000 })}>Add 5 min</button>
      {/if}
      <button class="btn quiet danger" onclick={() => call("session.stop")}>End stack</button>
    </div>

    <div class="tl">
      <Timeline blocks={s.phases} now={ref} height={16} />
      <div class="tl-ends muted num">
        <span>{clock(s.started_at_ms)}</span>
        <span>Block {s.current + 1} of {s.phases.length}</span>
        <span>{clock(s.ends_at_ms)}</span>
      </div>
    </div>

    <div class="cols">
      <section>
        <div class="h2row">
          <h2>Coming up</h2>
          {#if s.status !== "wind_down"}
            <button class="btn quiet add" aria-pressed={adding} onclick={() => (adding = !adding)}><Icon name="plus" size={14} />Add a split</button>
          {/if}
        </div>
        {#if adding}
          <div class="addlist">
            {#each app.splits as sp (sp.id)}
              <button class="btn" onclick={() => append(sp.id)}>{sp.name}</button>
            {/each}
          </div>
        {/if}
        {#each coming as p (p.index)}
          <div class="block">
            <i class="dot {p.kind}"></i>
            <div class="bmeta">
              <span class="truncate">{p.kind === "focus" ? "Focus" : "Rest"} with {p.source.name}</span>
              <span class="muted num">{clock(p.start_ms)}, {span(Math.round((p.end_ms - p.start_ms) / 1000))}</span>
            </div>
            <button class="btn quiet" onclick={() => pickFor(p.kind, "session", label(p))}>Change</button>
          </div>
        {:else}
          <p class="muted">This is the last block.</p>
        {/each}
      </section>

      <section>
        <h2>Next songs</h2>
        {#if landAfter === -1}<div class="mark {coming[0]?.kind}">{coming[0]?.kind === "focus" ? "Focus" : "Rest"} starts after this song</div>{/if}
        {#each upcoming as t, i (t.uri + i)}
          {#if landAfter === -1 || (landAfter != null && i > landAfter)}
            <!-- songs past the landing belong to the old playlist and will not play -->
          {:else}
            <div class="song">
              <Cover src={t.image_url} name={t.album?.name ?? t.name} size={32} />
              <div class="smeta">
                <span class="truncate">{t.name}</span>
                <span class="muted truncate">{t.artists.map((a) => a.name).join(", ")}</span>
              </div>
              <span class="muted num">{dur(t.duration_ms)}</span>
            </div>
            {#if landAfter === i}<div class="mark {coming[0]?.kind}">{coming[0]?.kind === "focus" ? "Focus" : "Rest"} starts here</div>{/if}
          {/if}
        {:else}
          {#if landAfter !== -1}<p class="muted">Spotify has not shared the queue yet.</p>{/if}
        {/each}
      </section>
    </div>
  {/if}
</div>

<style>
  .page {
    --tone: var(--focus);
  }
  .page.rest {
    --tone: var(--rest);
  }
  .top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    max-width: 860px;
  }
  .word {
    font: 500 26px/1.15 var(--ui);
    letter-spacing: -0.01em;
    color: var(--tone);
  }
  .hero {
    display: flex;
    align-items: center;
    gap: 34px;
    margin-top: 26px;
  }
  .count {
    font: 500 132px/0.9 var(--display);
    font-variant-numeric: lining-nums tabular-nums;
    letter-spacing: -0.02em;
    color: var(--tone);
    display: flex;
    align-items: baseline;
  }
  .count .colon {
    opacity: 0.45;
    margin: 0 0.02em;
    transform: translateY(-0.06em);
  }
  .count .ss {
    opacity: 0.55;
  }
  .count.over {
    color: var(--ash);
  }
  .plus {
    font-size: 0.5em;
    margin-right: 0.08em;
    transform: translateY(-0.5em);
  }
  .landing {
    margin-top: 18px;
    color: var(--ash);
    font-size: 14px;
    max-width: 70ch;
  }
  .source {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-top: 30px;
    max-width: 860px;
  }
  .sname {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .sname > :first-child {
    color: var(--bone);
    font-size: 15px;
    font-weight: 500;
  }
  .locked {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--ash);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 22px;
  }
  .tl {
    margin-top: 38px;
    max-width: 860px;
  }
  .tl-ends {
    display: flex;
    justify-content: space-between;
    margin-top: 10px;
    font-size: 12px;
  }
  .cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 48px;
    margin-top: 40px;
    max-width: 860px;
  }
  h2 {
    font: 500 13px/1 var(--ui);
    color: var(--ash);
    margin-bottom: 12px;
  }
  .h2row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
  }
  .add {
    height: 24px;
    padding: 0 8px;
    margin-top: -6px;
    font-size: 12px;
  }
  .addlist {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 0 0 10px;
  }
  .block,
  .song {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 7px 0;
  }
  .bmeta,
  .smeta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .bmeta > :first-child,
  .smeta > :first-child {
    color: var(--text);
  }
  .bmeta .muted,
  .smeta .muted,
  .song > .muted,
  .sname .muted {
    font-size: 12px;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 2px;
    flex: none;
  }
  .dot.focus {
    background: var(--focus);
  }
  .dot.rest {
    box-shadow: inset 0 0 0 1.5px var(--rest);
  }
  .mark {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 6px 0;
    font-size: 12px;
    color: var(--rest);
  }
  .mark.focus {
    color: var(--focus);
  }
  .mark::after {
    content: "";
    flex: 1;
    height: 1px;
    background: currentColor;
    opacity: 0.5;
  }
  .done {
    max-width: 860px;
  }
  .done .word {
    color: var(--bone);
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 28px;
  }
  @media (max-width: 900px) {
    .count {
      font-size: 96px;
    }
    .cols {
      grid-template-columns: 1fr;
      gap: 28px;
    }
  }
</style>
