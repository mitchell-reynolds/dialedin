<script lang="ts">
  // dialedin's mark: a half note whose head is a timer ring. The long arc is the
  // focus share of the hour, the short arc the rest. Same geometry as the app icon.
  let { size = 22 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="210 190 620 640" fill="none" aria-hidden="true">
  <path d="M445 462.1A148 148 0 1 1 295.8 643.3" stroke="currentColor" stroke-width="58" stroke-linecap="round" />
  <path d="M293.4 589.9A148 148 0 0 1 406.7 465.8" stroke="currentColor" stroke-width="58" stroke-linecap="round" opacity="0.5" />
  <path d="M588 610V250" stroke="currentColor" stroke-width="58" stroke-linecap="round" />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
