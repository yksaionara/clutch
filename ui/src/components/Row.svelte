<script lang="ts">
  import type { Snippet } from "svelte";
  let { label, hint = "", children }: { label: string; hint?: string; children: Snippet } = $props();
</script>

<div class="row-setting">
  <div class="text">
    <div class="label">{label}</div>
    {#if hint}<div class="hint">{hint}</div>{/if}
  </div>
  <div class="control">{@render children()}</div>
</div>

<style>
  .row-setting {
    display: flex;
    align-items: center;
    gap: 24px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .row-setting:last-child {
    border-bottom: 0;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .label {
    font-weight: 560;
  }
  .hint {
    color: var(--dim);
    font-size: 12.5px;
    margin-top: 2px;
    max-width: 560px;
  }
  .control {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
</style>
