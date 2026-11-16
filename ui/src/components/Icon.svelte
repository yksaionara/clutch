<script lang="ts">
  import { icons, type IconName } from "../lib/icons";
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<span class="icon" style="width:{size}px;height:{size}px">{@html icons[name]}</span>

<style>
  .icon {
    display: inline-flex;
    flex: none;
  }
  .icon :global(svg) {
    width: 100%;
    height: 100%;
  }
</style>
