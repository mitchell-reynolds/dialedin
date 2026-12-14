<script lang="ts">
  // Small stroke icons, drawn on a 24 grid. `solid` shapes are filled.
  const ICONS: Record<string, { d: string; solid?: boolean }[]> = {
    play: [{ d: "M7.5 4.8v14.4a.6.6 0 0 0 .92.5l11.1-7.2a.6.6 0 0 0 0-1L8.42 4.3a.6.6 0 0 0-.92.5z", solid: true }],
    pause: [{ d: "M6.5 5h4v14h-4zM13.5 5h4v14h-4z", solid: true }],
    next: [{ d: "M5 5.6v12.8a.5.5 0 0 0 .78.42L15 12.4a.5.5 0 0 0 0-.8L5.78 5.18A.5.5 0 0 0 5 5.6z", solid: true }, { d: "M18 5v14" }],
    prev: [{ d: "M19 5.6v12.8a.5.5 0 0 1-.78.42L9 12.4a.5.5 0 0 1 0-.8l9.22-6.42a.5.5 0 0 1 .78.42z", solid: true }, { d: "M6 5v14" }],
    shuffle: [{ d: "M3 7h3.2c2 0 3.2.9 4.3 2.6l3 4.8c1.1 1.700 2.300 2.600 4.300 2.600H21M18 4l3 3-3 3M3 17h3.200c1.400 0 2.400-.5 3.200-1.400M14.300 8.400C15.100 7.500 16.100 7 17.500 7H21M18 14l3 3-3 3" }],
    repeat: [{ d: "M17 3l3 3-3 3M4 11V9a3 3 0 0 1 3-3h13M7 21l-3-3 3-3M20 13v2a3 3 0 0 1-3 3H4" }],
    repeat_one: [{ d: "M17 3l3 3-3 3M4 11V9a3 3 0 0 1 3-3h13M7 21l-3-3 3-3M20 13v2a3 3 0 0 1-3 3H4M11.200 10.800l1.300-.8v4.500" }],
    search: [{ d: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4" }],
    library: [{ d: "M5 4v16M10 4v16M14.500 5.500l4.500 14" }],
    heart: [{ d: "M12 20s-7-4.400-7-10a4 4 0 0 1 7-2.600A4 4 0 0 1 19 10c0 5.600-7 10-7 10z" }],
    plus: [{ d: "M12 5v14M5 12h14" }],
    minus: [{ d: "M5 12h14" }],
    x: [{ d: "M6 6l12 12M18 6L6 18" }],
    check: [{ d: "M5 12.500l4.500 4.500L19 7.500" }],
    left: [{ d: "M14.500 5.500L8 12l6.500 6.500" }],
    right: [{ d: "M9.500 5.500L16 12l-6.500 6.500" }],
    up: [{ d: "M6 14.500L12 8.500l6 6" }],
    down: [{ d: "M6 9.500l6 6 6-6" }],
    lock: [{ d: "M7 11V8a5 5 0 0 1 10 0v3M6 11h12v9H6z" }],
    device: [{ d: "M4 5h16v11H4zM9 20h6M12 16v4" }],
    speaker: [{ d: "M7 3h10v18H7zM12 16a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5zM12 7h.010" }],
    phone: [{ d: "M8 3h8v18H8zM11.500 18h1" }],
    volume: [{ d: "M4 9.500v5h3.500L12 18.500v-13L7.500 9.500zM15.500 9a4 4 0 0 1 0 6M18 6.500a7.500 7.500 0 0 1 0 11" }],
    bell: [{ d: "M6 16.500V11a6 6 0 0 1 12 0v5.500l1.500 1.500h-15zM10 20.500a2 2 0 0 0 4 0" }],
    clock: [{ d: "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM12 8v4.500l3 1.500" }],
    queue: [{ d: "M4 7h11M4 12h11M4 17h7M18 13.500v6M15 16.500h6" }],
    settings: [{ d: "M4 7h9M17 7h3M4 17h3M11 17h9M15 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM9 19a2 2 0 1 0 0-4 2 2 0 0 0 0 4z" }],
    trash: [{ d: "M5 7h14M10 7V4.500h4V7M7 7l1 13h8l1-13" }],
    edit: [{ d: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3" }],
    help: [{ d: "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM9.800 9.500a2.300 2.300 0 1 1 3.300 2.100c-.700.400-1.100.900-1.100 1.700M12 16.300h.010" }],
    skip: [{ d: "M6 6l6 6-6 6M13 6l6 6-6 6" }],
    stop: [{ d: "M7 7h10v10H7z" }],
    copy: [{ d: "M9 9h10v11H9zM5 15V4h10" }],
    in_order: [{ d: "M4 7h12M4 12h12M4 17h12M19 5v14M17 17l2 2 2-2" }],
    note: [{ d: "M9 18V6l10-2v12" }, { d: "M6.500 20.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5zM16.500 18.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5z" }],
  };

  let { name, size = 18 }: { name: string; size?: number } = $props();
  const parts = $derived(ICONS[name] ?? []);
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
  {#each parts as p}
    <path
      d={p.d}
      fill={p.solid ? "currentColor" : "none"}
      stroke={p.solid ? "none" : "currentColor"}
      stroke-width="1.7"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  {/each}
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
