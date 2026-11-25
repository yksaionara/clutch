<script lang="ts">
  import type { Snippet } from "svelte";
  let { label, hint = "", children, below }: { label: string; hint?: string; children?: Snippet; below?: Snippet } = $props();
</script>

<div class="row-setting">
  <div class="main">
    <div class="text">
      <div class="label">{label}</div>
      {#if hint}<div class="hint">{hint}</div>{/if}
    </div>
    {#if children}<div class="control">{@render children()}</div>{/if}
  </div>
  {#if below}<div class="below">{@render below()}</div>{/if}
</div>

<style>
  .row-setting {
    padding: 16px 0;
    border-bottom: 1px solid var(--line);
  }
  .row-setting:last-child {
    border-bottom: 0;
  }
  .main {
    display: flex;
    align-items: center;
    gap: 24px;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .label {
    font-weight: 650;
    font-size: 14px;
  }
  .hint {
    color: var(--text-2);
    font-size: 13px;
    margin-top: 3px;
    max-width: 640px;
    line-height: 1.5;
  }
  .control {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .below {
    margin-top: 12px;
  }
</style>
