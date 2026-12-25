<script lang="ts">
  let { value = $bindable(""), onchange, allowMouse = false, placeholder = "Not set" }: { value?: string; onchange?: (v: string) => void; allowMouse?: boolean; placeholder?: string } = $props();
  let listening = $state(false);

  const named: Record<string, string> = {
    " ": "Space",
    Insert: "Insert",
    Delete: "Delete",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    Pause: "Pause",
    ScrollLock: "ScrollLock",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Tab: "Tab",
    CapsLock: "CapsLock",
  };

  function keyName(e: KeyboardEvent): string | null {
    const k = e.key;
    if (["Control", "Shift", "Alt", "Meta"].includes(k)) return null;
    if (/^F\d{1,2}$/.test(k)) return k;
    if (e.code.startsWith("Numpad") && /^\d$/.test(e.code.slice(6))) return "Num" + e.code.slice(6);
    if (e.code.startsWith("Key")) return e.code.slice(3);
    if (e.code.startsWith("Digit")) return e.code.slice(5);
    if (e.code === "Backquote") return "Backtick";
    return named[k] ?? null;
  }

  function onkey(e: KeyboardEvent) {
    if (!listening) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      listening = false;
      return;
    }
    if (e.key === "Backspace") {
      value = "";
      listening = false;
      onchange?.(value);
      return;
    }
    const name = keyName(e);
    if (!name) return;
    const parts = [e.ctrlKey && "Ctrl", e.shiftKey && "Shift", e.altKey && "Alt", name].filter(Boolean);
    value = parts.join("+");
    listening = false;
    onchange?.(value);
  }

  function onmouse(e: MouseEvent) {
    if (!listening || !allowMouse) return;
    const map: Record<number, string> = { 1: "Mouse3", 3: "Mouse4", 4: "Mouse5" };
    if (map[e.button]) {
      e.preventDefault();
      value = map[e.button];
      listening = false;
      onchange?.(value);
    }
  }
</script>

<svelte:window onkeydown={onkey} onmousedown={onmouse} />

<button type="button" class="hk" class:listening onclick={() => (listening = !listening)}>
  {#if listening}
    <span class="pulse">Press a key… <span class="faint">(Esc cancel · Backspace clear)</span></span>
  {:else if value}
    {#each value.split("+") as part, i}{#if i > 0}<span class="plus">+</span>{/if}<kbd>{part}</kbd>{/each}
  {:else}
    <span class="faint">{placeholder}</span>
  {/if}
</button>

<style>
  .hk {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    min-width: 200px;
    height: 40px;
    padding: 0 12px;
    border-radius: 7px;
    border: 1px solid transparent;
    background: var(--bg);
    cursor: pointer;
    transition: border-color var(--t);
  }
  .hk kbd {
    background: transparent;
    border: 0;
    padding: 0 2px;
    color: var(--text);
    font-size: 12.5px;
  }
  .hk:hover {
    border-color: var(--line-2);
  }
  .hk.listening {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px var(--accent-soft);
  }
  .plus {
    color: var(--faint);
    font-size: 11px;
  }
  .pulse {
    color: var(--accent-text);
    font-size: 12.5px;
  }
</style>
