<script lang="ts">
  import { call, closeHelp } from "../lib/store.svelte";
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && closeHelp()} />

{#snippet link(text: string, url: string)}<a
    href={url}
    onclick={(e) => {
      e.preventDefault();
      void call("app.open", { url });
    }}>{text}</a
  >{/snippet}

<div class="scrim" role="presentation" onclick={closeHelp}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-label="How dialedin Works">
  <h1>How dialedin Works</h1>
  <p>
    dialedin: a minimalist {@render link("pomodoro timer", "https://en.wikipedia.org/wiki/Pomodoro_Technique")} playing your favorite
    focus music & recharging sounds, inspired by {@render link(
      "deep work principles",
      "https://en.wikipedia.org/wiki/Cal_Newport#Attention_management",
    )}
  </p>

  <h2>Pomo = Focus Block + Recharge Block</h2>
  <p>When each Block has its own distinct sound, you know what to do when the music changes</p>

  <h2>Schedule = Pomo⁺</h2>
  <p>
    Pomodoros should work around your Schedule so you can be optimally productive. A Schedule is a saved set of Pomos, eg one
    for Mondays. Editing a Schedule changes only that Schedule, until you press Start schedule
  </p>

  <h2>Session</h2>
  <p>
    Your Session is what runs now: a Schedule you started, or Pomos you put together on the Session page. Drag a Pomo or a
    Schedule from the left onto it to add more. Starting a Schedule replaces your Session. A Session will end either when:
    you complete all your Pomos; or, you specify your ending time
  </p>
  <p>At the very end of your Session, the music will gradually fade and an optional bell will ring</p>

  <h2>Timer & Sound</h2>
  <p>The Timer keeps going even if you pause your music. You’ll also see a Timer of your current active Block in your menu bar</p>
  <p>
    During your current active Focus Block, you may only ⏮️⏯️⏭️ but the current Sound is locked-in in dialedin. During Recharge
    Blocks, you may make adjustments to current or upcoming Sounds
  </p>
  <p>
    Within each Block, dialedin waits for a song to end so the current Block ends <em>roughly</em> on time. If no song ends
    close enough, the music fades for a moment. Keep in mind the next Block starts playing when its time comes. This is
    intentional to be a gentle reminder to Recharge or to Focus
  </p>

  <h2>Pomo Presets & Philosophy of Time</h2>
  <p>Right-click to change a preset but we recommend sticking with our three</p>
  <p>
    The {@render link("Maker Schedule, Manager Schedule", "https://www.paulgraham.com/makersschedule.html")} is for faster cycle
    times frequently present in startup or professional environments. Deep Work is our research-backed suggestion for your most
    demanding tasks
  </p>

  <h2>Spotify</h2>
  <p>
    dialedin plays through the Spotify app on your Mac, with no sign-in. The first time, macOS asks whether dialedin may
    control Spotify: choose Allow. You must keep Spotify open/hidden on the same Mac as dialedin
  </p>
  <p>
    Add your music on the Music page: in Spotify choose Share, then Copy link, on a playlist, an album or an artist, and paste
    it. Spotify Premium is not required, but without it ads play inside your Blocks
  </p>

  <button class="btn primary big" onclick={closeHelp}>Got it</button>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.6);
    z-index: 40;
  }
  .sheet {
    position: fixed;
    z-index: 41;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(640px, calc(100vw - 48px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    padding: 34px 38px 30px;
    border-radius: 16px;
    background: var(--raise);
    border: 1px solid var(--line-strong);
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  h1 {
    font: 500 24px/1.2 var(--ui);
    color: var(--bone);
    margin-bottom: 12px;
  }
  h2 {
    color: var(--bone);
    font: 600 15px/1.3 var(--ui);
    margin-top: 20px;
  }
  p {
    margin-top: 5px;
    color: var(--ash);
    line-height: 1.55;
    font-size: 14px;
  }
  a {
    color: var(--recharge);
  }
  .btn {
    margin-top: 26px;
  }
</style>
