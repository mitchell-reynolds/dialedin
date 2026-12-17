<script lang="ts">
  import { app, call, go, learnName, live, playback, playingFrom, progressMs, secsLeft, togglePlay } from "../lib/store.svelte";
  import { countdown, dur } from "../lib/time";
  import Cover from "./Cover.svelte";
  import DeviceMenu from "./DeviceMenu.svelte";
  import Icon from "./Icon.svelte";

  const pb = $derived(playback());
  const item = $derived(pb?.item ?? null);
  const pos = $derived(progressMs());
  const s = $derived(live());
  const phase = $derived(s ? s.phases[s.current] : null);
  const volume = $derived(pb?.device.volume_percent ?? null);

  $effect(() => {
    const uri = pb?.context_uri;
    if (uri && uri !== phase?.source.uri) void learnName(uri);
  });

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
      <Cover src={item.image_url} name={item.album?.name ?? item.name} size={56} />
      <div class="meta">
        <div class="title truncate">{item.name}</div>
        <div class="sub truncate">{item.artists.map((a) => a.name).join(", ")}</div>
        {#if playingFrom()}
          <div class="sub from"><Icon name="spotify" size={14} /><span class="truncate">{playingFrom()}</span></div>
        {/if}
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
    {#if phase && app.route.name !== "session"}
      <button class="chip figure {phase.kind}" onclick={() => go({ name: "session" })} title="Back to your session">{countdown(secsLeft())}</button>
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
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.75fr) minmax(0, 1fr);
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
  .sub {
    color: var(--sp-sub);
    font-size: 12px;
  }
  .from {
    display: flex;
    align-items: center;
    gap: 5px;
    margin-top: 1px;
  }
  .center {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: center;
    justify-self: center;
    width: 100%;
    max-width: 520px;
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
    height: 30px;
    padding: 0 12px;
    border-radius: 8px;
    background: var(--select);
    outline: 1px solid rgba(250, 249, 245, 0.35);
    outline-offset: -1px;
    font-size: 18px;
    color: var(--focus);
  }
  .chip.recharge {
    color: var(--recharge);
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
  @media (max-width: 900px) {
    .vol {
      display: none;
    }
  }
</style>
