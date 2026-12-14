<script lang="ts">
  import Icon from "./Icon.svelte";

  // Album art when Spotify provides it; otherwise a quiet monogram tile whose
  // tint is derived from the name, so lists stay scannable without images.
  let {
    src = null,
    name = "",
    size = 48,
    round = false,
    icon = null,
    fluid = false,
  }: { src?: string | null; name?: string; size?: number; round?: boolean; icon?: string | null; fluid?: boolean } = $props();

  const hue = $derived.by(() => {
    let h = 7;
    for (const c of name) h = (h * 31 + c.charCodeAt(0)) % 360;
    return h;
  });
  const letter = $derived((name.trim()[0] ?? "").toUpperCase());
</script>

<div
  class="cover"
  class:round
  class:fluid
  style:width={fluid ? undefined : `${size}px`}
  style:height={fluid ? undefined : `${size}px`}
  style:background={src ? undefined : `hsl(${hue} 9% 20%)`}
>
  {#if src}
    <img {src} alt="" loading="lazy" draggable="false" />
  {:else if icon}
    <Icon name={icon} size={Math.max(14, size * 0.42)} />
  {:else}
    <span style:font-size="{(fluid ? 132 : size) * 0.5}px" style:color={`hsl(${hue} 18% 62%)`}>{letter}</span>
  {/if}
</div>

<style>
  .cover {
    display: grid;
    place-items: center;
    border-radius: 4px;
    overflow: hidden;
    flex: none;
    color: var(--ash);
  }
  .round {
    border-radius: 50%;
  }
  .fluid {
    width: 100%;
    aspect-ratio: 1;
    border-radius: 6px;
  }
  .fluid.round {
    border-radius: 50%;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  span {
    font-family: var(--display);
    font-weight: 600;
    line-height: 1;
    transform: translateY(-2%);
  }
</style>
