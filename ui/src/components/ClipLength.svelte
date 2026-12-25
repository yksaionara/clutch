<script lang="ts">
  import { LENGTHS, MAX_LENGTH, clampLength, fromParts, isPreset, lengthName, toParts } from "../lib/length";

  type Props = {
    /** Seconds; null means "use the global setting" and needs `inherit`. */
    value: number | null;
    onchange: (seconds: number | null) => void;
    max?: number;
    /** Offer "Use global setting"; its length is what Custom starts from. */
    inherit?: number;
    /** Buttons instead of a menu. */
    chips?: boolean;
  };
  let { value, onchange, max = MAX_LENGTH, inherit, chips = false }: Props = $props();

  const offered = $derived(LENGTHS.filter((l) => l <= max));
  // Custom stays open on a length that is also in the menu, e.g. 1 m : 00 s.
  let picked = $state(false);
  const custom = $derived(value !== null && (picked || !isPreset(value, max)));
  const parts = $derived(toParts(value ?? 0));
  let minBox = $state<HTMLInputElement>();
  let secBox = $state<HTMLInputElement>();

  function choose(v: string) {
    picked = v === "custom";
    if (picked) {
      if (value === null) onchange(clampLength(inherit ?? 30, max));
    } else onchange(v === "inherit" ? null : Number(v));
  }

  function commit() {
    if (!minBox || !secBox || value === null) return;
    const next = fromParts(minBox.value, secBox.value, value, max);
    const p = toParts(next);
    minBox.value = p.m;
    secBox.value = p.s;
    if (next !== value) {
      picked = true;
      onchange(next);
    }
  }

  function keys(e: KeyboardEvent, step: number) {
    const box = e.currentTarget as HTMLInputElement;
    if (e.key === "Enter") box.blur();
    else if (e.key === "Escape") {
      if (minBox) minBox.value = parts.m;
      if (secBox) secBox.value = parts.s;
      box.blur();
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      // Shown right away, saved when the box is left.
      e.preventDefault();
      if (!minBox || !secBox || value === null) return;
      const now = fromParts(minBox.value, secBox.value, value, max);
      const p = toParts(clampLength(now + (e.key === "ArrowUp" ? step : -step), max));
      minBox.value = p.m;
      secBox.value = p.s;
    }
  }

  const digits = (e: Event) => {
    const box = e.currentTarget as HTMLInputElement;
    box.value = box.value.replace(/\D/g, "");
  };
  // Clicking anywhere in a box selects the number, so typing replaces it.
  const selectAll = (e: Event) => (e.currentTarget as HTMLInputElement).select();
</script>

<div class="clip-length" class:chips>
  {#if chips}
    {#each offered as l}
      <button type="button" class="chip" class:on={!custom && value === l} onclick={() => choose(String(l))}>{lengthName(l)}</button>
    {/each}
    <button type="button" class="chip" class:on={custom} onclick={() => choose("custom")}>Custom</button>
  {:else}
    <select aria-label="Clip length" value={custom ? "custom" : value === null ? "inherit" : String(value)} onchange={(e) => choose(e.currentTarget.value)}>
      {#if inherit !== undefined}<option value="inherit">Use global setting</option>{/if}
      {#each offered as l}<option value={String(l)}>{lengthName(l)}</option>{/each}
      <option value="custom">Custom</option>
    </select>
  {/if}
  {#if custom}
    <div class="time" role="group" aria-label="Custom clip length" onfocusout={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && commit()}>
      <label class="box"><input bind:this={minBox} type="text" inputmode="numeric" maxlength="2" aria-label="Minutes" value={parts.m} oninput={digits} onfocus={selectAll} onclick={selectAll} onkeydown={(e) => keys(e, 60)} /><span>m</span></label>
      <span class="colon">:</span>
      <label class="box"><input bind:this={secBox} type="text" inputmode="numeric" maxlength="2" aria-label="Seconds" value={parts.s} oninput={digits} onfocus={selectAll} onclick={selectAll} onkeydown={(e) => keys(e, 1)} /><span>s</span></label>
    </div>
  {/if}
</div>

<style>
  .clip-length {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .clip-length.chips {
    flex-wrap: wrap;
  }
  select {
    width: 128px;
    height: 40px;
    flex: 1 0 auto;
    background-color: var(--bg);
    border-color: transparent;
    cursor: pointer;
  }
  .time {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .box {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 6px;
    width: 64px;
    height: 40px;
    padding: 0 12px 0 8px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    background: var(--bg);
    cursor: text;
    transition: border-color var(--t);
  }
  .box:hover {
    border-color: var(--line-2);
  }
  .box:focus-within {
    border-color: var(--accent-line);
  }
  .box input,
  .box input:focus {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    background: transparent;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .box span,
  .colon {
    color: var(--dim);
  }
  .chips .box {
    height: 30px;
  }
</style>
