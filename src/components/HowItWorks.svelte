<script lang="ts">
  import { closeHelp, landingWindow } from "../lib/store.svelte";
  import { dur } from "../lib/time";
  import Signature from "./Signature.svelte";

  const w45 = landingWindow(45 * 60);
  const points = [
    {
      title: "A split has two sides",
      text: "Focus and rest each get their own music. When the sound changes, the block changed. There are no alarms between blocks.",
    },
    {
      title: "Times are approximate, on purpose",
      text: `DialedIn lets a song finish instead of cutting it off. A 45 minute block ends between ${dur(w45[0] * 1000)} and ${dur(w45[1] * 1000)}, usually a little over. Skip songs as often as you like; the block still lands in that range.`,
    },
    {
      title: "Focus music is locked",
      text: "While a focus block runs you can skip and queue songs, but you cannot switch to other music. Rest music can change any time, and so can whatever comes next.",
    },
    {
      title: "Stack splits to fill your time",
      text: "Line up as many splits as you want. Set a finish time and the blocks adjust to meet it. The last one fades out over a couple of minutes and ends with a single soft bell.",
    },
    {
      title: "Spotify plays the music",
      text: "DialedIn controls Spotify, it does not replace it. Keep the Spotify app open on this Mac (hidden is fine) or use any other Spotify device. Premium is required.",
    },
  ];
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && closeHelp()} />

<div class="scrim" role="presentation" onclick={closeHelp}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-label="How DialedIn works">
  <div class="head">
    <Signature focus={45} rest={15} active="focus" size={40} />
    <h1>How DialedIn works</h1>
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
