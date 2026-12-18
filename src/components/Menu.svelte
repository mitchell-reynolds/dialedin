<script lang="ts">
  import { menu } from "../lib/menu.svelte";

  let el = $state<HTMLElement>();
  let shift = $state({ x: 0, y: 0 });
  /** What had the focus when the menu opened. It gets it back. */
  let opener: Element | null = null;

  $effect(() => {
    if (!menu.open || !el) return;
    const box = el.getBoundingClientRect();
    const fit = (at: number, size: number, room: number) => Math.min(0, room - 8 - (at + size));
    shift = { x: fit(menu.open.x, box.width, window.innerWidth), y: fit(menu.open.y, box.height, window.innerHeight) };
    if (!el.contains(document.activeElement)) opener = document.activeElement;
    el.querySelector<HTMLElement>("button:not(:disabled)")?.focus();
  });

  function close() {
    menu.open = null;
    if (opener instanceof HTMLElement) opener.focus();
  }

  function pick(run: () => void) {
    close();
    run();
  }

  function outside(e: Event) {
    if (menu.open && !el?.contains(e.target as Node)) menu.open = null;
  }

  function key(e: KeyboardEvent) {
    if (!menu.open) return;
    if (e.key === "Escape" || e.key === "Tab") close();
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const items = [...(el?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    items[(at + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
  }
</script>

<svelte:window onpointerdowncapture={outside} onkeydown={key} onblur={() => (menu.open = null)} onresize={() => (menu.open = null)} />

{#if menu.open}
  <div class="menu" role="menu" aria-label={menu.open.label} bind:this={el} style:left="{menu.open.x + shift.x}px" style:top="{menu.open.y + shift.y}px">
    {#each menu.open.items as item}
      <button role="menuitem" disabled={item.disabled} onclick={() => pick(item.onpick)}>
        <span class="truncate">{item.label}</span>
        {#if item.detail}<span class="detail figure">{item.detail}</span>{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  .menu {
    position: fixed;
    z-index: 70;
    display: flex;
    flex-direction: column;
    min-width: 132px;
    max-width: 280px;
    max-height: 60vh;
    overflow-y: auto;
    padding: 5px;
    border-radius: 10px;
    background: var(--raise);
    border: 1px solid var(--line-strong);
    box-shadow: 0 14px 34px rgba(0, 0, 0, 0.55);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 18px;
    min-height: 32px;
    padding: 0 10px;
    border-radius: 6px;
    color: var(--text);
    text-align: left;
    flex: none;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--select);
    color: var(--bone);
    outline: none;
  }
  button:disabled {
    opacity: 0.4;
  }
  .detail {
    color: var(--ash);
    font-size: 14px;
    flex: none;
  }
</style>
