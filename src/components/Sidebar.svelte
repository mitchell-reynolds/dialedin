<script lang="ts">
  import { addToDay, app, editPomo, go, isBrowsing, live, openDay } from "../lib/store.svelte";
  import type { Day, Pomo } from "../lib/types";
  import Brand from "./Brand.svelte";
  import Icon from "./Icon.svelte";
  import SideSection from "./SideSection.svelte";
  import Signature from "./Signature.svelte";

  const run = $derived(live());
  const home = $derived(app.route.name === "home");
  const inDay = (d: Day) => d.pomos.flatMap((id) => app.pomos.find((p) => p.id === id) ?? []);
</script>

<aside>
  <div class="drag" data-tauri-drag-region></div>
  <button class="brand" onclick={() => go({ name: "home" })} aria-label="dialedin home"><Brand /></button>

  <nav>
    <button class="item" aria-current={home ? "page" : undefined} onclick={() => go({ name: "home" })}>
      <Icon name="clock" />
      <span>Your Day</span>
      {#if run}<i class="live {run.phases[run.current].kind}"></i>{/if}
    </button>
    <button class="item" aria-current={isBrowsing() ? "page" : undefined} onclick={() => go({ name: "spotify" })}>
      <Icon name="library" />
      <span>Spotify</span>
    </button>
  </nav>

  <div class="saved">
    <SideSection title="Days" items={app.days} empty="Saved days appear here." newLabel="New day" onnew={() => openDay()}>
      {#snippet row(d: Day)}
        <button class="entry open" class:on={home && !run && app.day.id === d.id} onclick={() => openDay(d)} title="Open {d.name}">
          <span class="truncate">{d.name}</span>
          <span class="shape" aria-hidden="true">
            {#each inDay(d) as p}
              <i class="focus" style:flex-grow={p.focus.secs}></i><i class="recharge" style:flex-grow={p.recharge.secs}></i>
            {/each}
          </span>
        </button>
      {/snippet}
    </SideSection>
    <SideSection title="Pomos" items={app.pomos} empty="Saved pomos appear here." newLabel="New pomo" onnew={() => editPomo()}>
      {#snippet row(p: Pomo)}
        <div class="entry" class:on={app.route.name === "editor" && app.editor?.pomo.id === p.id}>
          <button class="open" onclick={() => editPomo(p)} title="Edit {p.name}">
            <span class="truncate">{p.name}</span>
            <Signature pomo={p} size={17} inline />
          </button>
          <button class="icon-btn add" onclick={() => addToDay(p)} title="Add to your day" aria-label="Add {p.name} to your day">
            <Icon name="plus" size={15} />
          </button>
        </div>
      {/snippet}
    </SideSection>
  </div>

  <div class="foot">
    <button class="item" onclick={() => (app.help = true)}><Icon name="help" /><span>How it works</span></button>
    <button class="item" aria-current={app.route.name === "settings" ? "page" : undefined} onclick={() => go({ name: "settings" })}>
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
  .focus {
    background: var(--focus);
  }
  .recharge {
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
    border-radius: 8px;
  }
  .entry:hover {
    background: rgba(250, 249, 245, 0.05);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 34px;
    padding: 0 10px;
    color: var(--text);
    text-align: left;
  }
  button.entry {
    flex: none;
  }
  .shape {
    display: flex;
    gap: 1px;
    width: 76px;
    height: 8px;
    border-radius: 2px;
    overflow: hidden;
    flex: none;
  }
  .shape i {
    flex: 1 1 0;
  }
  .shape .recharge {
    margin-right: 1px;
  }
  .add {
    display: none;
  }
  .entry:hover .add,
  .entry:focus-within .add {
    display: inline-grid;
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
