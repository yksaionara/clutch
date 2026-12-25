<script lang="ts">
  let { checked = $bindable(false), disabled = false, onchange }: { checked?: boolean; disabled?: boolean; onchange?: (v: boolean) => void } = $props();
</script>

<span class="wrap" class:off={disabled}>
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label="Toggle"
    class="toggle"
    class:on={checked}
    {disabled}
    onclick={() => {
      checked = !checked;
      onchange?.(checked);
    }}
  >
    <span class="knob"></span>
  </button>
</span>

<style>
  .wrap { display: inline-flex; flex: none; }
  .wrap.off { opacity: 0.4; }
  .toggle { position: relative; width: 46px; height: 28px; flex: none; padding: 0; border: 0; border-radius: 999px; background: var(--raise-2); cursor: pointer; transition: background 260ms var(--ease); }
  .toggle.on { background: var(--accent); }
  .toggle:disabled { cursor: default; }
  .knob { position: absolute; top: 4px; left: 4px; width: 20px; height: 20px; border-radius: 10px; background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, 0.35); transition: transform 460ms var(--spring), width 200ms var(--ease), background 260ms; }
  .on .knob { transform: translateX(18px); background: var(--accent-ink); }
  .toggle:active:not(:disabled) .knob { width: 25px; }
  .on:active:not(:disabled) .knob { transform: translateX(13px); }
</style>
