<script lang="ts">
  // The music a block can play. dialedin cannot look into anyone's Spotify
  // library, so music gets here by its link: copied in Spotify, pasted here.
  // Liked Songs is always there.
  import { addMusic, app, call, loadMusic } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";
  import Tile from "./Tile.svelte";

  const demo = $derived(app.status?.demo ?? false);
  let link = $state("");
  let adding = $state(false);

  // The demo has a shelf of its own.
  $effect(() => {
    void demo;
    void loadMusic();
  });

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!link.trim() || adding) return;
    adding = true;
    if (await addMusic(link)) link = "";
    adding = false;
  }
</script>

<div class="sp">
  <div class="sp-pad">
    <h1 class="sp-title">Music</h1>
    {#if demo}
      <p class="muted how">The demo plays music of its own. Leave the demo to add yours.</p>
    {:else}
      <form class="add" onsubmit={add}>
        <label class="box">
          <Icon name="link" />
          <input bind:value={link} placeholder="Paste a Spotify link to a playlist, an album or an artist" aria-label="Spotify link" spellcheck="false" autocomplete="off" />
        </label>
        <button class="pill light" disabled={!link.trim() || adding}>{adding ? "Adding" : "Add"}</button>
      </form>
      <p class="muted how">
        In Spotify, open a playlist, an album or an artist, then choose Share and Copy link.
        <button class="pill small" onclick={() => call("app.open", { url: "spotify:" })}>Open Spotify</button>
      </p>
    {/if}

    <div class="grid" aria-label="Your music">
      {#each app.music as source (source.uri)}<Tile {source} />{/each}
    </div>
  </div>
</div>

<style>
  .add {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 20px;
    max-width: 640px;
  }
  .box {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 1;
    min-width: 0;
    height: 44px;
    padding: 0 16px 0 14px;
    border-radius: 999px;
    background: var(--sp-ctrl);
    color: var(--sp-sub);
  }
  .box:focus-within {
    outline: 2px solid #fff;
    color: #fff;
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    background: none;
    border: 0;
    outline: none;
    color: #fff;
    font-size: 14px;
    user-select: text;
    -webkit-user-select: text;
  }
  input::placeholder {
    color: var(--sp-sub);
  }
  .add .pill {
    height: 44px;
    padding: 0 24px;
  }
  .how {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    margin-top: 12px;
  }
  .small {
    height: 26px;
    padding: 0 12px;
    font-size: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 30px 24px;
    margin-top: 34px;
  }
</style>
