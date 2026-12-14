<script lang="ts">
  // Split's mark: a half note whose head is a timer ring, split into a long
  // arc (focus) and a short arc (rest).
  let { size = 22 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 64 64" fill="none" aria-hidden="true">
  <!-- long arc: three quarters of the ring -->
  <path d="M27 29.200A14 14 0 1 1 13.200 43" stroke="currentColor" stroke-width="5" stroke-linecap="round" />
  <!-- short arc: the remaining quarter, lighter -->
  <path d="M13.900 37.800A14 14 0 0 1 21.800 30" stroke="currentColor" stroke-width="5" stroke-linecap="round" opacity="0.45" />
  <!-- stem -->
  <path d="M41 43V9" stroke="currentColor" stroke-width="5" stroke-linecap="round" />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
