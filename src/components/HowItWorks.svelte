<script lang="ts">
  // The words of this dialog are docs/How_dialedin_works.md, shown as written.
  // They are the author's. Nothing here rewords them.
  import words from "../../docs/How_dialedin_works.md?raw";
  import { parse } from "../lib/markdown";
  import { call, closeHelp } from "../lib/store.svelte";

  const blocks = parse(words);
  const title = blocks.find((b) => b.level === 1)?.spans.map((s) => s.text).join("") ?? "";
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && closeHelp()} />

<div class="scrim" role="presentation" onclick={closeHelp}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-label={title}>
  <div class="words">
    {#each blocks as block}
      <svelte:element this={block.level === 0 ? "p" : block.level === 1 ? "h1" : "h2"}>
        {#each block.spans as span}
          {#if span.url}
            <a
              href={span.url}
              class:em={span.italic}
              onclick={(e) => {
                e.preventDefault();
                void call("app.open", { url: span.url });
              }}>{span.text}</a
            >
          {:else if span.italic}<em>{span.text}</em>{:else if span.bold && block.level === 0}<strong>{span.text}</strong>{:else}{span.text}{/if}
        {/each}
      </svelte:element>
    {/each}
  </div>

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
  .em {
    font-style: italic;
  }
  .btn {
    margin-top: 26px;
  }
</style>
