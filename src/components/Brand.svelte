<script lang="ts">
  // dialedin's mark and name. The mark is a half note whose head is a timer ring:
  // the long arc is the focus share of the hour, the short arc the recharge.
  // Same geometry as the app icon.
  let { size = 24 }: { size?: number } = $props();
</script>

<span class="brand" style:font-size="{size * 0.71}px">
  <svg width={size} height={size} viewBox="210 190 620 640" fill="none" stroke-width="58" stroke-linecap="round" aria-hidden="true">
    <path d="M445 462.1A148 148 0 1 1 295.8 643.3M588 610V250" />
    <path class="in" d="M293.4 589.9A148 148 0 0 1 406.7 465.8" />
  </svg>
  <span>dialed<span class="in">in</span></span>
</span>

<style>
  .brand {
    display: inline-flex;
    align-items: center;
    gap: 0.5em;
    font-weight: 600;
    line-height: 1;
    letter-spacing: -0.01em;
    color: var(--recharge);
  }
  svg {
    display: block;
    flex: none;
  }
  path {
    stroke: var(--recharge);
  }
  path.in {
    stroke: var(--bone);
  }
  .in {
    color: var(--bone);
  }
</style>
