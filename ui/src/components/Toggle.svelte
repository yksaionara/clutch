<script lang="ts">
  let { checked = $bindable(false), disabled = false, onchange }: { checked?: boolean; disabled?: boolean; onchange?: (v: boolean) => void } = $props();
</script>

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

<style>
  .toggle {
    position: relative;
    width: 40px;
    height: 23px;
    flex: none;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: var(--raise);
    cursor: pointer;
    padding: 0;
    transition: background var(--t) var(--ease), border-color var(--t);
  }
  .toggle.on {
    background: var(--accent);
    border-color: transparent;
  }
  .toggle:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 17px;
    height: 17px;
    border-radius: 50%;
    background: #e9e9f2;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.4);
    transition: transform var(--t) var(--ease);
  }
  .on .knob {
    transform: translateX(17px);
    background: white;
  }
</style>
