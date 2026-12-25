<script lang="ts">
  import { store } from "../lib/store.svelte";
  import Icon from "../components/Icon.svelte";
  import Toggle from "../components/Toggle.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let preset = $state(store.settings?.preset ?? "competitive");
  let updates = $state(true);
  let autostart = $state(store.settings?.start_with_windows ?? true);

  async function done() {
    await store.saveSettings({ preset, check_updates: updates, start_with_windows: autostart }, true);
    localStorage.setItem("clutch.welcomed", "1");
    onclose();
  }
</script>

<div class="backdrop">
  <div class="card welcome fade-up">
    <div class="hero">
      <div class="logo"><Icon name="logo" size={30} /></div>
      <h1>Welcome to Clutch</h1>
      <p class="muted">Lightweight clipping that stays out of your way. No watermarks, no account, no ads.</p>
    </div>
    <div class="how">
      <div><kbd>{store.settings?.hotkeys.save_replay || "F8"}</kbd><span>saves the last {store.settings?.replay_seconds ?? 30} seconds, anytime</span></div>
      <div><kbd>{store.settings?.hotkeys.toggle_recording || "F9"}</kbd><span>starts or stops a full recording</span></div>
      <div><Icon name="phone" /><span>All your clips on your phone: open the phone tab and scan one code</span></div>
    </div>
    <div class="label">Recording quality</div>
    <div class="presets">
      {#each [["competitive", "Competitive", "1080p60 · lowest impact"], ["balanced", "Balanced", "1080p120"], ["high", "High", "1440p60"], ["max", "Maximum", "Native · HEVC"]] as [id, name, desc]}
        <button class:on={preset === id} onclick={() => (preset = id)}><b>{name}</b><span>{desc}</span></button>
      {/each}
    </div>
    <div class="opts">
      <label><Toggle bind:checked={autostart} /><span>Start Clutch with Windows (tiny tray app)</span></label>
      <label><Toggle bind:checked={updates} /><span>Check for updates automatically (contacts GitHub once a day)</span></label>
    </div>
    <button class="btn primary lg" onclick={done}>Let's go</button>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: var(--titlebar) 0 0;
    z-index: 60;
    background: rgba(5, 5, 9, 0.8);
    backdrop-filter: blur(8px);
    display: grid;
    place-items: center;
  }
  .welcome {
    width: 540px;
    padding: 28px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    background: linear-gradient(160deg, rgba(255, 178, 57, 0.12), transparent 40%), var(--panel);
    box-shadow: var(--shadow);
  }
  .hero {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
  }
  .hero p {
    margin: 0;
  }
  .logo {
    width: 64px;
    height: 64px;
    border-radius: 18px;
    display: grid;
    place-items: center;
    background: var(--grad);
    color: #0a0a0a;
    box-shadow: 0 12px 40px rgba(255, 178, 57, 0.4);
    margin-bottom: 4px;
  }
  .how {
    display: flex;
    flex-direction: column;
    gap: 9px;
    padding: 14px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
  }
  .how div {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text-2);
  }
  .how kbd {
    min-width: 34px;
    text-align: center;
  }
  .label {
    font-size: 12px;
    font-weight: 600;
    color: var(--dim);
    margin-bottom: -10px;
  }
  .presets {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .presets button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 10px 12px;
    border-radius: 11px;
    border: 1px solid var(--line);
    background: var(--bg-2);
    cursor: pointer;
    text-align: left;
  }
  .presets span {
    font-size: 12px;
    color: var(--dim);
  }
  .presets button.on {
    border-color: rgba(255, 178, 57, 0.6);
    background: var(--accent-soft);
  }
  .opts {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .opts label {
    display: flex;
    align-items: center;
    gap: 12px;
    color: var(--text-2);
    cursor: pointer;
  }
</style>
