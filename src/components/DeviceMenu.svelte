<script lang="ts">
  import { app, call } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  /** What this computer is called in the list while its Spotify app is closed. */
  const HERE = "This Mac";

  let open = $state(false);
  /** The Spotify app on this computer is being started. */
  let starting = $state(false);

  const snap = $derived(app.snap);
  const devices = $derived(snap?.devices ?? []);
  const playingOn = $derived(snap?.playback?.device ?? devices.find((d) => d.is_active) ?? null);
  /** The Spotify app on this computer, when it is open. */
  const here = $derived(devices.find((d) => d.id === snap?.here_device) ?? null);
  const others = $derived(devices.filter((d) => d.id !== here?.id));
  /** The device with the check mark: the one picked here, or else the one the music is on. */
  const picked = $derived(snap?.chosen_device ?? playingOn?.id ?? null);
  const movingTo = $derived(snap?.moving_to ?? null);
  const title = $derived.by(() => {
    if (starting) return "Starting Spotify on this Mac";
    const to = devices.find((d) => d.id === movingTo);
    if (to) return `Moving to ${to.name}`;
    return playingOn ? `Playing on ${playingOn.name}` : "Choose a device";
  });

  function iconFor(kind: string) {
    const k = kind.toLowerCase();
    if (k.includes("phone") || k.includes("tablet")) return "phone";
    if (k.includes("speaker") || k.includes("avr") || k.includes("cast")) return "speaker";
    return "device";
  }

  // Spotify does not say when a device comes or goes, so the list is read
  // again and again for as long as it is on screen.
  $effect(() => {
    if (!open) return;
    void call("player.refresh", {}, true);
    const timer = setInterval(() => void call("player.devices", {}, true), 3000);
    return () => clearInterval(timer);
  });

  async function pick(id: string) {
    open = false;
    await call("player.transfer", { device_id: id });
  }

  /** This computer: its Spotify app is started first if it is closed, which takes a few seconds. */
  async function pickHere() {
    if (here) return pick(here.id);
    if (starting) return;
    starting = true;
    const moved = await call("player.transfer_here");
    starting = false;
    if (moved !== undefined) open = false;
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (open = false)} />

{#snippet mark(id: string | null, busy: boolean)}
  {#if busy || (id !== null && id === movingTo)}
    <span class="spin" role="status" aria-label="Working on it"></span>
  {:else if id !== null && id === picked}
    <Icon name="check" size={16} />
  {/if}
{/snippet}

<div class="wrap">
  <button class="icon-btn" class:missing={!playingOn} class:busy={starting || movingTo !== null} aria-pressed={open} onclick={() => (open = !open)} {title} aria-label="Devices">
    <Icon name={playingOn ? iconFor(playingOn.kind) : "device"} />
  </button>
  {#if open}
    <button class="scrim" onclick={() => (open = false)} aria-label="Close devices"></button>
    <div class="menu" role="menu">
      <p class="head">Play on</p>
      <button class="dev" class:on={!!here && here.id === picked} role="menuitemradio" aria-checked={!!here && here.id === picked} disabled={starting || here?.is_restricted} onclick={pickHere}>
        <Icon name="device" />
        <span class="label">
          <span class="truncate">{here?.name ?? HERE}</span>
          {#if !here}
            <small>{starting ? "Starting Spotify" : "Opens Spotify in the background"}</small>
          {:else if here.name !== HERE}
            <small>{HERE}</small>
          {/if}
        </span>
        {@render mark(here?.id ?? null, starting)}
      </button>
      {#each others as d (d.id)}
        <button class="dev" class:on={d.id === picked} role="menuitemradio" aria-checked={d.id === picked} disabled={d.is_restricted} onclick={() => pick(d.id)}>
          <Icon name={iconFor(d.kind)} />
          <span class="label">
            <span class="truncate">{d.name}</span>
            {#if d.is_restricted}<small>Spotify does not let other apps play here</small>{/if}
          </span>
          {@render mark(d.id, false)}
        </button>
      {/each}
      <p class="hint">Spotify only lists the speakers it is connected to. If one is missing, start the music on it from the Spotify app, and it shows up here.</p>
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
  .busy :global(svg) {
    animation: pulse 1.1s ease-in-out infinite;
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
    width: 300px;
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
    min-height: 38px;
    padding: 5px 8px;
    border-radius: 7px;
    color: var(--sp-text);
    text-align: left;
  }
  .dev:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.08);
  }
  .dev:disabled {
    color: var(--sp-sub);
  }
  .label {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  small {
    font-size: 12px;
    color: var(--sp-sub);
  }
  .spin {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.25);
    border-top-color: #fff;
    animation: spin 0.8s linear infinite;
  }
  .hint {
    margin-top: 6px;
    padding: 8px 8px 2px;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 12px;
    line-height: 1.45;
    color: var(--sp-sub);
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }
</style>
