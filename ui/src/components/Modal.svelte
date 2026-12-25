<script lang="ts">
  import type { Snippet } from "svelte";
  import { fade, scale } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { ms } from "../lib/motion";
  import Icon from "./Icon.svelte";
  let { title, onclose, width = 480, children, footer }: { title: string; onclose: () => void; width?: number; children: Snippet; footer?: Snippet } = $props();
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

<div class="backdrop" role="presentation" transition:fade|global={{ duration: ms(200) }} onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="modal" transition:scale|global={{ duration: ms(320), start: 0.93, easing: cubicOut }} style="width:{width}px" role="dialog" aria-modal="true" aria-label={title}>
    <header>
      <h2>{title}</h2>
      <button class="btn ghost icon sm" onclick={onclose} aria-label="Close"><Icon name="x" /></button>
    </header>
    <div class="body">{@render children()}</div>
    {#if footer}<footer>{@render footer()}</footer>{/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; z-index: 50; background: rgba(0, 0, 0, 0.6); display: grid; place-items: center; }
  .modal { max-width: calc(100vw - 48px); max-height: calc(100vh - 48px); display: flex; flex-direction: column; background: var(--panel); border: 1px solid var(--line-2); border-radius: 24px; box-shadow: var(--shadow); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 20px 20px 6px 24px; }
  h2 { font-size: 20px; }
  .body { padding: 10px 24px 22px; overflow: auto; }
  footer { display: flex; justify-content: flex-end; gap: 10px; padding: 0 24px 22px; }
</style>
