<script lang="ts">
  import { addToStack, app, editSplit, go, session } from "../lib/store.svelte";
  import { ratio } from "../lib/time";
  import type { Route } from "../lib/types";
  import Icon from "./Icon.svelte";
  import Mark from "./Mark.svelte";

  const nav: { route: Route; label: string; icon: string }[] = [
    { route: { name: "search" }, label: "Search", icon: "search" },
    { route: { name: "library" }, label: "Library", icon: "library" },
  ];
  const browsing = ["library", "liked", "playlist", "album", "artist"];
  const live = $derived(!!session() && session()!.status !== "done");

  function isCurrent(r: Route) {
    if (r.name === "library") return browsing.includes(app.route.name);
    return app.route.name === r.name;
  }
</script>

<aside>
  <div class="drag" data-tauri-drag-region></div>
  <button class="brand" onclick={() => go({ name: "home" })} aria-label="DialedIn home">
    <Mark size={24} />
    <span>DialedIn</span>
  </button>

  <nav>
    <button class="item" aria-current={app.route.name === "home" ? "page" : undefined} onclick={() => go({ name: "home" })}>
      <Icon name="clock" />
      <span>{live ? "Session" : "Stack"}</span>
      {#if live}<i class="live" class:rest={session()!.phases[session()!.current]?.kind === "rest"}></i>{/if}
    </button>
    {#each nav as n}
      <button class="item" aria-current={isCurrent(n.route) ? "page" : undefined} onclick={() => go(n.route)}>
        <Icon name={n.icon} />
        <span>{n.label}</span>
      </button>
    {/each}
  </nav>

  <div class="section">
    <span>Splits</span>
    <button class="icon-btn" onclick={() => editSplit()} title="New split" aria-label="New split"><Icon name="plus" size={16} /></button>
  </div>
  <div class="splits">
    {#each app.splits as s (s.id)}
      <div class="split" class:on={app.route.name === "editor" && app.editor?.split.id === s.id}>
        <button class="open" onclick={() => editSplit(s)} title="Edit {s.name}">
          <span class="ratio">{ratio(s.focus.secs, s.rest.secs)}</span>
          <span class="truncate">{s.name}</span>
        </button>
        <button class="icon-btn add" onclick={() => addToStack(s.id)} title="Add to the stack" aria-label="Add {s.name} to the stack">
          <Icon name="plus" size={15} />
        </button>
      </div>
    {:else}
      <p class="empty">Saved splits appear here.</p>
    {/each}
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
    height: 34px;
    flex: none;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 10px 14px;
    color: var(--bone);
    font: 600 17px/1 var(--ui);
    letter-spacing: -0.01em;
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
    background: var(--focus);
    margin-left: auto;
  }
  .live.rest {
    background: var(--rest);
  }
  .section {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 22px 4px 6px 10px;
    color: var(--dim);
    font-size: 12px;
  }
  .splits {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .split {
    display: flex;
    align-items: center;
    border-radius: 8px;
    padding-right: 2px;
  }
  .split:hover {
    background: rgba(250, 249, 245, 0.05);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 9px;
    height: 34px;
    padding: 0 10px;
    text-align: left;
    color: var(--text);
  }
  .ratio {
    font: 700 14px/1 var(--display);
    color: var(--bone);
    min-width: 38px;
  }
  .add {
    opacity: 0;
  }
  .split:hover .add,
  .add:focus-visible {
    opacity: 1;
  }
  .empty {
    padding: 4px 10px;
    color: var(--dim);
    font-size: 12px;
  }
  .foot {
    padding-top: 8px;
    border-top: 1px solid var(--line);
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
