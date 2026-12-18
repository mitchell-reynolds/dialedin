<script lang="ts">
  import { AUTOMATION_SETTINGS, app, call, setDemo, updateSettings } from "../lib/store.svelte";
  import { dur } from "../lib/time";

  const st = $derived(app.status!);
  const set = $derived(st.settings);
</script>

<div class="page">
  <h1 class="page-title">dialedin</h1>

  <section>
    <h2>The end of your Session</h2>
    <label class="line">
      <span>
        <b>Fade out</b>
        <small>The music gets quieter in three steps before the bell. {set.wind_down_secs === 0 ? "Off: it stops at full volume." : `Now ${dur(set.wind_down_secs * 1000)}.`}</small>
      </span>
      <input type="range" min="0" max="300" step="30" aria-label="Fade out, in seconds" value={set.wind_down_secs} onchange={(e) => updateSettings({ wind_down_secs: Number(e.currentTarget.value) })} />
    </label>
    <label class="line">
      <span><b>Bell</b><small>One soft bell when your Session is over. Blocks inside it never ring.</small></span>
      <span class="pair">
        <button class="btn" onclick={() => call("app.test_bell")}>Hear it</button>
        <input type="checkbox" checked={set.bell} onchange={(e) => updateSettings({ bell: e.currentTarget.checked })} />
      </span>
    </label>
    <label class="line">
      <span><b>Stop the music at the end</b><small>Pause Spotify after the fade. Turn off to let the last playlist keep playing.</small></span>
      <input type="checkbox" checked={set.pause_at_end} onchange={(e) => updateSettings({ pause_at_end: e.currentTarget.checked })} />
    </label>
  </section>

  <section>
    <h2>Spotify</h2>
    <div class="line">
      <span><b>The Spotify app</b><small>dialedin plays through the Spotify app on this Mac, with no sign-in. Keep Spotify open. It can stay hidden.</small></span>
      <button class="btn" onclick={() => call("spotify.launch")}>Open Spotify</button>
    </div>
    <label class="line">
      <span><b>Open Spotify when it is closed</b><small>When a session starts, or a block's music has to play.</small></span>
      <input type="checkbox" checked={set.launch_spotify} onchange={(e) => updateSettings({ launch_spotify: e.currentTarget.checked })} />
    </label>
    <div class="line">
      <span>
        <b>Permission</b>
        <small>macOS asks once whether dialedin may control Spotify. If you chose Don't Allow, turn it on in System Settings, under Privacy & Security, Automation.</small>
      </span>
      <button class="btn" onclick={() => call("app.open", { url: AUTOMATION_SETTINGS })}>Open System Settings</button>
    </div>
  </section>

  <section>
    <h2>Demo</h2>
    <div class="line">
      <span>
        <b>{st.demo ? "The demo is on" : "Try dialedin without Spotify"}</b>
        <small>Simulated music at 30x speed, with no sound. The demo keeps pomos and schedules of its own, apart from yours.</small>
      </span>
      <button class="btn" onclick={() => setDemo(!st.demo)}>{st.demo ? "Leave the demo" : "Try the demo"}</button>
    </div>
  </section>

  <p class="about">dialedin {st.version}. Not affiliated with Spotify.</p>
</div>

<style>
  section {
    max-width: 720px;
    margin-top: 34px;
  }
  h2 {
    font: 500 13px/1 var(--ui);
    color: var(--ash);
    padding-bottom: 10px;
    border-bottom: 1px solid var(--line);
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .line > span:first-child {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  b {
    font-weight: 500;
    color: var(--bone);
    font-size: 14px;
  }
  small {
    color: var(--ash);
    font-size: 12px;
    line-height: 1.45;
    max-width: 56ch;
  }
  .pair {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  input[type="checkbox"] {
    width: 16px;
    height: 16px;
    accent-color: var(--bone);
    flex: none;
  }
  input[type="range"] {
    width: 180px;
    accent-color: var(--bone);
    flex: none;
  }
  .about {
    margin-top: 28px;
    color: var(--dim);
    font-size: 12px;
  }
</style>
