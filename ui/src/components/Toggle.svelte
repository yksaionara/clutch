<script lang="ts">
  let { checked = $bindable(false), disabled = false, label = true, onchange }: { checked?: boolean; disabled?: boolean; label?: boolean; onchange?: (v: boolean) => void } = $props();
</script>

<span class="wrap" class:off={disabled}>
  {#if label}<span class="state">{checked ? "ON" : "OFF"}</span>{/if}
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
  .wrap {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    flex: none;
  }
  .wrap.off {
    opacity: 0.4;
  }
  .state {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-2);
    width: 24px;
    text-align: right;
  }
  .toggle {
    position: relative;
    width: 38px;
    height: 22px;
    flex: none;
    border-radius: 999px;
    border: 0;
    background: #3a3a3a;
    cursor: pointer;
    padding: 0;
    transition: background var(--t) var(--ease);
  }
  .toggle.on {
    background: #fff;
  }
  .toggle:disabled {
    cursor: default;
  }
  .knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #8d8d8d;
    transition: transform var(--t) var(--ease), background var(--t);
  }
  .on .knob {
    transform: translateX(16px);
    background: #0a0a0a;
  }
</style>
