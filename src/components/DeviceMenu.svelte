<script lang="ts">
  import { app, call } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let open = $state(false);
  const devices = $derived(app.snap?.devices ?? []);
  const active = $derived(app.snap?.playback?.device ?? devices.find((d) => d.is_active) ?? null);

  function iconFor(kind: string) {
    const k = kind.toLowerCase();
    if (k.includes("phone") || k.includes("tablet")) return "phone";
    if (k.includes("speaker") || k.includes("avr") || k.includes("cast")) return "speaker";
    return "device";
  }

  async function toggle() {
    open = !open;
    if (open) await call("player.refresh", {}, true);
  }

  async function pick(id: string) {
    open = false;
    await call("player.transfer", { device_id: id });
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (open = false)} />

<div class="wrap">
  <button class="icon-btn" class:missing={!active} aria-pressed={open} onclick={toggle} title={active ? `Playing on ${active.name}` : "Choose a device"} aria-label="Devices">
    <Icon name={active ? iconFor(active.kind) : "device"} />
  </button>
  {#if open}
    <button class="scrim" onclick={() => (open = false)} aria-label="Close devices"></button>
    <div class="menu" role="menu">
      <p class="head">Play on</p>
      {#each devices as d (d.id)}
        <button class="dev" role="menuitemradio" aria-checked={d.is_active} aria-selected={d.is_active} disabled={d.is_restricted} onclick={() => pick(d.id)}>
          <Icon name={iconFor(d.kind)} />
          <span class="truncate">{d.name}</span>
          {#if d.is_active}<Icon name="check" size={16} />{/if}
        </button>
      {:else}
        <p class="none">No Spotify device is awake. Open Spotify on this Mac (it can stay hidden) or on your phone.</p>
      {/each}
      <button class="btn" onclick={() => call("spotify.launch")}>Open Spotify on this Mac</button>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
  }
  .missing {
    color: var(--danger);
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
  }
  .menu {
    position: absolute;
    right: 0;
    bottom: 40px;
    width: 280px;
    padding: 10px;
    border-radius: 12px;
    background: var(--sp-hi);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.6);
    z-index: 31;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .head {
    padding: 4px 8px 6px;
    font-weight: 700;
    color: #fff;
  }
  .dev {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 38px;
    padding: 0 8px;
    border-radius: 7px;
    color: var(--sp-text);
    text-align: left;
  }
  .dev span {
    flex: 1;
  }
  .dev:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.08);
  }
  .none {
    padding: 4px 8px 8px;
    color: var(--sp-sub);
    line-height: 1.45;
  }
  .btn {
    margin-top: 8px;
    justify-content: center;
  }
</style>
