<script lang="ts">
  import { app, call, uninstall, updateSettings } from "../lib/store.svelte";
  import { dur } from "../lib/time";

  const st = $derived(app.status!);
  const set = $derived(st.settings);
  let uninstalling = $state(false);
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
      <span>
        <b>{st.demo ? "Demo mode" : `Connected as ${st.user?.name ?? "unknown"}`}</b>
        <small>{st.demo ? "Simulated music, no account, no sound." : `Client ID ${st.client_id ?? ""}`}</small>
      </span>
      <button class="btn" onclick={() => call("auth.logout")}>{st.demo ? "Leave the demo" : "Disconnect"}</button>
    </div>
    <div class="line">
      <span><b>Playback device</b><small>dialedin plays through Spotify. If nothing is listed in the device menu, open Spotify on this Mac.</small></span>
      <button class="btn" onclick={() => call("spotify.launch")}>Open Spotify</button>
    </div>
  </section>

  {#if st.platform === "macos"}
    <section>
      <h2>Uninstall</h2>
      <div class="line">
        <span>
          <b>Uninstall dialedin</b>
          <small>Removes your pomos, schedules, settings and Spotify sign-in from this Mac, and moves dialedin to the Trash. To start over, download it again.</small>
        </span>
        {#if uninstalling}
          <span class="pair">
            <!-- svelte-ignore a11y_autofocus -->
            <button class="btn" autofocus onclick={() => (uninstalling = false)}>Cancel</button>
            <button class="btn danger" onclick={uninstall}>Uninstall and quit</button>
          </span>
        {:else}
          <button class="btn" onclick={() => (uninstalling = true)}>Uninstall</button>
        {/if}
      </div>
    </section>
  {/if}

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
