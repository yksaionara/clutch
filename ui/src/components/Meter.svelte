<script lang="ts">
  let { level = 0, width = 90 }: { level?: number; width?: number } = $props();
  // Perceptual scale: map peak amplitude to dBFS (-60..0).
  const pct = $derived(level <= 0.001 ? 0 : Math.max(0, Math.min(1, (20 * Math.log10(level) + 60) / 60)) * 100);
</script>

<div class="meter" style="width:{width}px" title="{pct.toFixed(0)}%">
  <div class="fill" class:hot={pct > 92} style="width:{pct}%"></div>
</div>

<style>
  .meter {
    height: 6px;
    border-radius: 6px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    overflow: hidden;
    flex: none;
  }
  .fill {
    height: 100%;
    background: linear-gradient(90deg, #22c55e, #84cc16 70%, #eab308);
    transition: width 90ms linear;
  }
  .fill.hot {
    background: linear-gradient(90deg, #22c55e, #eab308 70%, #ef4444);
  }
</style>
