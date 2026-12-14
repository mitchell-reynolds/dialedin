<script lang="ts">
  import { app, call, go, playback, progressMs, session, togglePlay } from "../lib/store.svelte";
  import { countdown, dur } from "../lib/time";
  import Cover from "./Cover.svelte";
  import DeviceMenu from "./DeviceMenu.svelte";
  import Icon from "./Icon.svelte";

  const pb = $derived(playback());
  const item = $derived(pb?.item ?? null);
  const pos = $derived(progressMs());
  const s = $derived(session());
  const phase = $derived(s && s.status !== "done" ? s.phases[s.current] : null);
  const left = $derived(phase && s ? countdown(Math.max(0, (s.phases.length === s.current + 1 ? s.ends_at_ms : s.target_ms) - app.now)) : null);
  const volume = $derived(pb?.device.volume_percent ?? null);

  function seek(e: MouseEvent) {
    if (!item) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const p = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    void call("player.seek", { ms: Math.round(p * item.duration_ms) });
  }

  function nextRepeat() {
    const order = ["off", "context", "track"] as const;
    const i = order.indexOf(pb?.repeat ?? "off");
    void call("player.repeat", { mode: order[(i + 1) % 3] });
  }

  let volTimer: ReturnType<typeof setTimeout> | undefined;
  function setVolume(e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value);
    clearTimeout(volTimer);
    volTimer = setTimeout(() => void call("player.volume", { percent: v }, true), 120);
  }
</script>

<footer>
  <div class="now">
    {#if item}
      <Cover src={item.image_url} name={item.album?.name ?? item.name} size={48} />
      <div class="meta">
        <div class="title truncate">{item.name}</div>
        <div class="artists truncate">
          {#each item.artists as a, i}
            {#if i > 0}, {/if}<button class="link" onclick={() => a.id && go({ name: "artist", id: a.id })}>{a.name}</button>
          {/each}
        </div>
      </div>
    {:else}
      <div class="idle muted">{pb ? "Nothing playing" : "No device"}</div>
    {/if}
  </div>

  <div class="center">
    <div class="transport">
      <button class="icon-btn" aria-pressed={pb?.shuffle ?? false} disabled={!pb} onclick={() => call("player.shuffle", { on: !pb?.shuffle })} title="Shuffle" aria-label="Shuffle">
        <Icon name="shuffle" size={17} />
      </button>
      <button class="icon-btn" disabled={!pb} onclick={() => call("player.previous")} title="Previous" aria-label="Previous"><Icon name="prev" /></button>
      <button class="playpause" disabled={!pb && !item} onclick={togglePlay} aria-label={pb?.is_playing ? "Pause" : "Play"}>
        <Icon name={pb?.is_playing ? "pause" : "play"} size={18} />
      </button>
      <button class="icon-btn" disabled={!pb} onclick={() => call("player.next")} title="Skip song" aria-label="Next"><Icon name="next" /></button>
      <button class="icon-btn" aria-pressed={(pb?.repeat ?? "off") !== "off"} disabled={!pb} onclick={nextRepeat} title="Repeat" aria-label="Repeat">
        <Icon name={pb?.repeat === "track" ? "repeat_one" : "repeat"} size={17} />
      </button>
    </div>
    <div class="scrub">
      <span class="num t">{item ? dur(pos) : "0:00"}</span>
      <button class="track" onclick={seek} disabled={!item} aria-label="Seek">
        <span class="bar"><span class="fill" style:width="{item ? (pos / Math.max(1, item.duration_ms)) * 100 : 0}%"></span></span>
      </button>
      <span class="num t">{item ? dur(item.duration_ms) : "0:00"}</span>
    </div>
  </div>

  <div class="side">
    {#if phase && left && app.route.name !== "home"}
      <button class="chip {phase.kind}" onclick={() => go({ name: "home" })} title="Back to the session">
        <span>{phase.kind === "focus" ? "Focus" : "Rest"}</span>
        <b class="num">{left[0]}:{left[1]}</b>
      </button>
    {/if}
    <DeviceMenu />
    {#if volume != null && pb?.device.supports_volume}
      <div class="vol" title="Volume">
        <Icon name="volume" size={17} />
        <input type="range" min="0" max="100" value={volume} oninput={setVolume} aria-label="Volume" />
      </div>
    {/if}
  </div>
</footer>

<style>
  footer {
    height: var(--player-h);
    background: var(--sp-elev);
    border-top: 1px solid rgba(255, 255, 255, 0.07);
    display: grid;
    grid-template-columns: minmax(180px, 1fr) minmax(280px, 520px) minmax(180px, 1fr);
    align-items: center;
    gap: 16px;
    padding: 0 16px;
    color: var(--sp-text);
  }
  .now {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .meta {
    min-width: 0;
  }
  .title {
    font-weight: 500;
    color: #fff;
  }
  .artists {
    color: var(--sp-sub);
    font-size: 12px;
  }
  .link:hover {
    color: #fff;
    text-decoration: underline;
  }
  .center {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: center;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .playpause {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    background: #fff;
    color: #000;
    display: grid;
    place-items: center;
  }
  .playpause:disabled {
    opacity: 0.4;
  }
  .playpause:hover:not(:disabled) {
    transform: scale(1.05);
  }
  .scrub {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
  }
  .t {
    font-size: 11px;
    color: var(--sp-sub);
    min-width: 34px;
    text-align: center;
  }
  .track {
    flex: 1;
    height: 14px;
    display: flex;
    align-items: center;
  }
  .bar {
    display: block;
    width: 100%;
    height: 4px;
    border-radius: 2px;
    background: rgba(255, 255, 255, 0.18);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    background: #fff;
    border-radius: 2px;
  }
  .side {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  .chip {
    display: flex;
    align-items: baseline;
    gap: 8px;
    height: 30px;
    padding: 0 12px;
    border-radius: 8px;
    background: var(--select);
    outline: 1px solid rgba(250, 249, 245, 0.35);
    outline-offset: -1px;
    color: var(--ash);
    font-size: 12px;
  }
  .chip b {
    font: 700 15px/30px var(--display);
    color: var(--focus);
  }
  .chip.rest b {
    color: var(--rest);
  }
  .vol {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--sp-sub);
  }
  input[type="range"] {
    width: 92px;
    height: 4px;
    accent-color: #fff;
  }
</style>
