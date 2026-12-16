<script lang="ts">
  import { closeHelp, landingWindow } from "../lib/store.svelte";
  import { dur } from "../lib/time";
  import Signature from "./Signature.svelte";

  const w45 = landingWindow(45 * 60);
  const points = [
    {
      title: "A pomo is a Focus Block and a Rest Block",
      text: "Each has its own music. When the sound changes, the block changed. Pick something clearly different for rest. With 0 minutes of rest, Focus Blocks run back to back.",
    },
    {
      title: "A schedule is the pomos you line up",
      text: "Click a pomo to add it, also while the schedule runs. If you set a finish time, the blocks stretch or shrink to meet it. At the end the music fades in three steps and one soft bell rings.",
    },
    {
      title: "Times are approximate, on purpose",
      text: `dialedin lets a song finish instead of cutting it off. A 45 minute block ends between ${dur(w45[0] * 1000)} and ${dur(w45[1] * 1000)}, usually a little over. With shuffle on, it may choose the last song so the block ends on time. In order is never reordered: it picks up where it stopped, and a long last song fades out.`,
    },
    {
      title: "The timer does not stop",
      text: "Pausing the music does not pause the timer. The next block starts its own music when its time comes.",
    },
    {
      title: "Focus music is locked",
      text: "During a Focus Block you can skip and queue songs, but not switch to other music. Click a later block in the timeline to change what it plays.",
    },
    {
      title: "Presets are starting points",
      text: "Manager mode is for days cut up by meetings, Maker mode for longer work, Deep work for the longest stretches. Right-click a preset to change it.",
    },
    {
      title: "Spotify plays the music",
      text: "Keep the Spotify app open on this Mac (hidden is fine) or use any other Spotify device. Premium is required.",
    },
  ];
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && closeHelp()} />

<div class="scrim" role="presentation" onclick={closeHelp}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-label="How dialedin works">
  <div class="head">
    <Signature focus={45} rest={15} active="focus" size={40} />
    <h1>How dialedin works</h1>
  </div>
  <dl>
    {#each points as p}
      <dt>{p.title}</dt>
      <dd>{p.text}</dd>
    {/each}
  </dl>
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
    width: min(620px, calc(100vw - 48px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    padding: 34px 38px 30px;
    border-radius: 16px;
    background: var(--raise);
    border: 1px solid var(--line-strong);
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 20px;
  }
  h1 {
    font: 500 24px/1.2 var(--ui);
    color: var(--bone);
  }
  dl {
    margin: 24px 0 26px;
  }
  dt {
    color: var(--bone);
    font-weight: 600;
    font-size: 14px;
    margin-top: 16px;
  }
  dd {
    margin: 3px 0 0;
    color: var(--ash);
    line-height: 1.55;
    font-size: 14px;
  }
</style>
