<script lang="ts">
  import { app, call, toast } from "../lib/store.svelte";
  import type { Side } from "../lib/types";
  import Brand from "./Brand.svelte";
  import Icon from "./Icon.svelte";
  import Signature from "./Signature.svelte";

  const st = $derived(app.status!);
  let clientId = $state(app.status?.client_id ?? "");
  let busy = $state(false);
  const DASHBOARD = "https://developer.spotify.com/dashboard";
  const side = (min: number): Side => ({ secs: min * 60, source: null, order: "shuffle" });
  const SAMPLE = { focus: side(45), recharge: side(15) };

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast("info", `Copied the ${what}.`);
    } catch {
      toast("error", "Could not copy. Select the text and copy it by hand.");
    }
  }

  async function connect() {
    busy = true;
    if (clientId.trim() !== (st.client_id ?? "")) {
      if ((await call("auth.set_client_id", { client_id: clientId })) === undefined) {
        busy = false;
        return;
      }
    }
    await call("auth.connect");
    busy = false;
  }
</script>

<div class="wrap">
  <div class="drag" data-tauri-drag-region></div>
  <div class="intro">
    <Brand size={34} />
    <h1>Two playlists.<br />One timer.</h1>
    <p>
      Focus to one soundtrack, recharge to another. dialedin switches the music when a block ends, on a song boundary, so you
      never need an alarm to know it is time to stop.
    </p>
    <div class="sample"><Signature pomo={SAMPLE} size={64} /><span>45 minutes of focus,<br />15 minutes of recharge.</span></div>
  </div>

  <div class="setup">
    {#if st.connection === "connecting"}
      <h2>Finish in your browser</h2>
      <p class="muted">Spotify opened in your browser to ask for permission. Approve it there and this window continues on its own.</p>
      <div class="row">
        <button class="btn" onclick={() => st.auth_url && copy(st.auth_url, "sign-in link")}><Icon name="copy" size={15} />Copy the sign-in link</button>
        <button class="btn quiet" onclick={() => call("auth.cancel")}>Cancel</button>
      </div>
    {:else}
      <h2>Connect Spotify</h2>
      <p class="muted">
        Spotify asks every personal app to use its own key, so setup takes about two minutes, once. You need Spotify
        Premium.
      </p>
      <ol>
        <li>
          <span>Open the Spotify developer dashboard and create an app. Any name works. Tick <b>Web API</b>.</span>
          <button class="btn" onclick={() => call("app.open", { url: DASHBOARD })}>Open the dashboard</button>
        </li>
        <li>
          <span>Paste this as the app's Redirect URI.</span>
          <button class="code selectable" onclick={() => copy(st.redirect_uri, "redirect URI")} title="Copy">
            {st.redirect_uri}<Icon name="copy" size={14} />
          </button>
        </li>
        <li>
          <span>Copy the app's Client ID from its settings and paste it here.</span>
          <input class="field" bind:value={clientId} placeholder="Client ID, 32 characters" spellcheck="false" autocomplete="off" aria-label="Spotify Client ID" />
        </li>
      </ol>
      {#if st.auth_error}<p class="err">{st.auth_error}</p>{/if}
      <div class="row">
        <button class="btn primary big" disabled={busy || clientId.trim().length < 16} onclick={connect}>Connect to Spotify</button>
        <button class="btn big quiet" onclick={() => call("demo.start", { rate: 30 })}>Try it without an account</button>
      </div>
      <p class="fine">
        Sign-in happens on spotify.com. dialedin never sees your password and stores only the access tokens Spotify issues,
        on this Mac. The demo uses simulated music at 30x speed and makes no sound.
      </p>
    {/if}
  </div>
</div>

<style>
  .wrap {
    height: 100%;
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 6fr);
    position: relative;
  }
  .drag {
    position: absolute;
    inset: 0 0 auto 0;
    height: 34px;
  }
  .intro {
    padding: 72px 56px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 22px;
    border-right: 1px solid var(--line);
  }
  h1 {
    font: 600 64px/0.98 var(--display);
    letter-spacing: -0.02em;
    color: var(--bone);
    margin-top: 8px;
  }
  .intro p {
    color: var(--ash);
    font-size: 15px;
    line-height: 1.55;
    max-width: 44ch;
  }
  .sample {
    display: flex;
    align-items: center;
    gap: 20px;
    color: var(--ash);
    margin-top: 12px;
  }
  .setup {
    padding: 72px 64px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 14px;
    background: var(--panel);
    overflow-y: auto;
  }
  h2 {
    font: 500 22px/1.2 var(--ui);
    color: var(--bone);
  }
  .setup > .muted {
    max-width: 58ch;
    line-height: 1.5;
    font-size: 14px;
  }
  ol {
    margin: 12px 0 4px;
    padding: 0;
    list-style: none;
    counter-reset: step;
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 560px;
  }
  li {
    counter-increment: step;
    display: grid;
    grid-template-columns: 30px 1fr;
    row-gap: 9px;
    align-items: start;
    line-height: 1.5;
  }
  li::before {
    content: counter(step);
    font: 500 24px/1 var(--display);
    font-variant-numeric: lining-nums;
    color: var(--bone);
    grid-row: 1 / 3;
  }
  li > :not(:first-child) {
    grid-column: 2;
    justify-self: start;
  }
  li b {
    color: var(--bone);
    font-weight: 600;
  }
  .code {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    height: 34px;
    padding: 0 12px;
    border-radius: 8px;
    background: var(--ink);
    border: 1px solid var(--line-strong);
    color: var(--bone);
    font: 13px/1 ui-monospace, "SF Mono", Menlo, monospace;
  }
  .code:hover {
    border-color: rgba(250, 249, 245, 0.7);
  }
  li .field {
    width: min(100%, 360px);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }
  .err {
    color: var(--danger);
    max-width: 58ch;
  }
  .fine {
    color: var(--dim);
    font-size: 12px;
    line-height: 1.5;
    max-width: 62ch;
    margin-top: 10px;
  }
  @media (max-width: 880px) {
    .wrap {
      grid-template-columns: 1fr;
      overflow-y: auto;
    }
    .intro {
      padding: 56px 40px 32px;
      border-right: 0;
    }
    h1 {
      font-size: 48px;
    }
    .setup {
      padding: 32px 40px 56px;
    }
  }
</style>
