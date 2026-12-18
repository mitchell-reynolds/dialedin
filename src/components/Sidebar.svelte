<script lang="ts">
  import { carry, dropzone } from "../lib/carry.svelte";
  import { addToSession, app, editPomo, go, isBrowsing, live, newSchedule, openSchedule, pomosOf, refOf } from "../lib/store.svelte";
  import type { Pomo, Schedule } from "../lib/types";
  import Brand from "./Brand.svelte";
  import Icon from "./Icon.svelte";
  import Shape from "./Shape.svelte";
  import SideSection from "./SideSection.svelte";
  import Signature from "./Signature.svelte";

  const run = $derived(live());
  const at = $derived(app.route);
  // The schedule being made is listed, without a name yet, until it is saved or emptied.
  const making = $derived((at.name === "schedule" && at.id === "") || app.draft.pomos.length > 0);
</script>

<aside>
  <div class="drag" data-tauri-drag-region></div>
  <button class="brand" onclick={() => go({ name: "session" })} aria-label="dialedin, your session"><Brand /></button>

  <nav>
    <button
      class="item"
      aria-current={at.name === "session" ? "page" : undefined}
      onclick={() => go({ name: "session" })}
      use:dropzone={(ref) => addToSession(ref)}
      title="Your session. Drop a pomo or a schedule here to add it."
    >
      <Icon name="clock" />
      <span>Session</span>
      {#if run}<i class="live {run.phases[run.current].kind}"></i>{/if}
    </button>
    <button class="item" aria-current={isBrowsing() ? "page" : undefined} onclick={() => go({ name: "spotify" })}>
      <Icon name="library" />
      <span>Spotify</span>
    </button>
  </nav>

  <div class="saved">
    <SideSection title="Schedules" items={app.schedules} empty={making ? "" : "Saved schedules appear here."} newLabel="New schedule" onnew={newSchedule} all={{ name: "schedules" }}>
      {#snippet first()}
        {#if making}
          <button class="entry" class:on={at.name === "schedule" && at.id === ""} onclick={newSchedule}>
            <span class="truncate">New schedule</span>
            <Shape pomos={pomosOf(app.draft)} />
          </button>
        {/if}
      {/snippet}
      {#snippet row(s: Schedule)}
        <button
          class="entry"
          class:on={at.name === "schedule" && at.id === s.id}
          onclick={() => openSchedule(s)}
          onpointerdown={(e) => carry(e, refOf.schedule(s))}
          title="Open {s.name}, or drag it onto your session"
        >
          <span class="truncate">{s.name}</span>
          <Shape pomos={pomosOf(s)} />
        </button>
      {/snippet}
    </SideSection>
    <SideSection title="Pomos" items={app.pomos} empty="Saved pomos appear here." newLabel="New pomo" onnew={() => editPomo()} all={{ name: "pomos" }}>
      {#snippet row(p: Pomo)}
        <button
          class="entry"
          class:on={at.name === "editor" && app.editor?.pomo.id === p.id}
          onclick={() => editPomo(p)}
          onpointerdown={(e) => carry(e, refOf.pomo(p))}
          title="Edit {p.name}, or drag it onto your session or a schedule"
        >
          <span class="truncate">{p.name}</span>
          <Signature pomo={p} size={17} inline />
        </button>
      {/snippet}
    </SideSection>
  </div>

  <div class="foot">
    <button class="item" onclick={() => (app.help = true)}><Icon name="help" /><span>How it works</span></button>
    <button class="item" aria-current={at.name === "settings" ? "page" : undefined} onclick={() => go({ name: "settings" })}>
      <Icon name="settings" /><span>Settings</span>
    </button>
    {#if app.status?.demo}
      <p class="demo">Demo: simulated music at {app.snap?.rate ?? 1}x speed, no sound.</p>
    {/if}
  </div>
</aside>

<style>
  aside {
    width: var(--sidebar-w);
    background: var(--ink);
    border-right: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0 10px 10px;
  }
  .drag {
    /* The window buttons sit here, and do not grow with the zoom. */
    height: calc(34px / var(--zoom, 1));
    flex: none;
  }
  .brand {
    padding: 6px 10px 14px;
    align-self: flex-start;
  }
  nav,
  .foot {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 10px;
    border-radius: 8px;
    color: var(--ash);
    text-align: left;
  }
  .item:hover {
    color: var(--bone);
    background: rgba(250, 249, 245, 0.05);
  }
  .item[aria-current="page"] {
    color: var(--bone);
  }
  .live {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    margin-left: auto;
  }
  .live.focus {
    background: var(--focus);
  }
  .live.recharge {
    background: var(--recharge);
  }
  .saved {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .entry {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    color: var(--text);
    text-align: left;
    touch-action: none;
  }
  .entry:hover {
    background: rgba(250, 249, 245, 0.05);
  }
  .foot {
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  @media (max-height: 560px) {
    aside {
      overflow-y: auto;
    }
    .saved {
      flex: none;
      overflow: visible;
      margin-bottom: 14px;
    }
  }
  .demo {
    margin: 8px 6px 2px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--raise);
    color: var(--ash);
    font-size: 12px;
    line-height: 1.4;
  }
</style>
