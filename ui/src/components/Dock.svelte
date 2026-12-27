<script lang="ts">
  // The recorder, always within reach at the bottom of the window: what it is doing, save a
  // clip, start a recording, take a screenshot.
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { api } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { duration, secondsLabel } from "../lib/format";
  import { ms } from "../lib/motion";
  import Icon from "./Icon.svelte";

  const st = $derived(store.status!);
  const recording = $derived(!!st.state.recording_kind);
  const ready = $derived(!!st.recorder && !st.state.paused);
  const status = $derived.by(() => {
    if (!store.connected) return { cls: "warn", text: "Connecting…" };
    if (st.state.paused) return { cls: "", text: "Paused" };
    if (recording) return { cls: "rec", text: duration((st.recorder?.stats.recording_secs ?? 0) * 1000) };
    if (st.state.game && st.state.capture_blocked) return { cls: "warn", text: `Can't see ${st.state.game.name}` };
    if (st.state.game) return { cls: "live", text: st.state.game.name };
    if (st.recorder) return { cls: "live", text: "Desktop" };
    if (st.state.recorder_error) return { cls: "warn", text: "Recorder error" };
    return { cls: "", text: "Waiting for a game" };
  });
  /** How full the replay buffer is. */
  const full = $derived(ready ? Math.min(1, (st.recorder?.stats.buffer_secs ?? 0) / st.replay.seconds) : 0);
  const shorter = $derived([5, 10, 15, 30, 45, 60, 120, 300, 600].filter((n) => n < st.replay.seconds));

  let saved = $state(false);
  let last = store.status?.state.last_clip_id;
  $effect(() => {
    const id = st.state.last_clip_id;
    if (id === last) return;
    last = id;
    if (!id) return;
    saved = true;
    const t = setTimeout(() => (saved = false), 1600);
    return () => clearTimeout(t);
  });

  async function call(path: string, body = {}) {
    try {
      await api.post(path, body);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }
</script>

<div class="dock" transition:fly={{ y: 90, duration: ms(420), easing: cubicOut }}>
  <button class="state {status.cls}" title={st.state.recorder_error ?? "Open the recorder"} onclick={() => store.go("record")}>
    <span class="dot {status.cls}"></span><span class="tabular name">{status.text}</span>
  </button>
  {#if st.state.game && !st.state.game.known}
    <button class="wrong" onclick={() => store.ignoreGame(st.state.game!.exe, st.state.game!.name)} title="Stop recording {st.state.game.name} and ignore it from now on">Not a game?</button>
  {/if}

  <div class="clip" class:ready class:saved>
    <button class="save" onclick={() => call("/api/replay/save")} disabled={!ready || st.state.saving} title={ready ? `Save the last ${secondsLabel(st.replay.seconds)}${st.hotkeys.save_replay ? ` (${st.hotkeys.save_replay})` : ""}` : "The replay buffer starts when a game is running"}>
      <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9.5" pathLength="1" /><circle class="fill" cx="12" cy="12" r="9.5" pathLength="1" stroke-dasharray="{full} 1" /><path class="tick" d="m8 12.3 2.8 2.8L16 9.6" pathLength="1" /></svg>
      <span>{saved ? "Saved" : st.state.saving ? "Saving…" : `Clip ${secondsLabel(st.replay.seconds)}`}</span>
    </button>
    {#if shorter.length}
      <label title="Save a shorter replay">
        <Icon name="chevronDown" size={14} />
        <select aria-label="Save a shorter replay" disabled={!ready || st.state.saving} onchange={(e) => {
          const seconds = Number(e.currentTarget.value);
          e.currentTarget.selectedIndex = 0;
          if (seconds) call("/api/replay/save", { seconds });
        }}>
          <option value="" disabled selected>Save last…</option>
          {#each shorter as n}<option value={n}>{secondsLabel(n)}</option>{/each}
        </select>
      </label>
    {/if}
  </div>

  <button class="act" class:rec={recording} onclick={() => call("/api/recording/toggle")} title="{recording ? 'Stop' : 'Start'} a long recording{st.hotkeys.toggle_recording ? ` (${st.hotkeys.toggle_recording})` : ''}" aria-label={recording ? "Stop recording" : "Start recording"}><span class="shape"></span></button>
  <button class="act" onclick={() => call("/api/screenshot")} title="Screenshot{st.hotkeys.screenshot ? ` (${st.hotkeys.screenshot})` : ''}" aria-label="Screenshot"><Icon name="camera" size={18} /></button>
  <button class="act" class:lit={st.autoclip} onclick={() => store.openSettings("autoclip")} title="Auto clipping is {st.autoclip ? 'on' : 'off'}" aria-label="Auto clipping settings"><Icon name="bolt" size={18} /></button>
</div>

<style>
  .dock { position: fixed; left: 50%; translate: -50% 0; bottom: 18px; z-index: 30; display: flex; align-items: center; gap: 4px; height: 56px; padding: 0 8px; border-radius: 20px; background: color-mix(in srgb, var(--panel-2) 86%, transparent); backdrop-filter: blur(18px) saturate(1.4); border: 1px solid var(--line-2); box-shadow: var(--shadow); view-transition-name: dock; }
  button { border: 0; background: none; color: var(--text-2); cursor: pointer; }
  .state { display: flex; align-items: center; gap: 10px; height: 40px; padding: 0 14px 0 12px; border-radius: 13px; font-weight: 600; font-size: 13.5px; transition: background var(--t), color var(--t); }
  .state:hover, .act:hover { background: var(--raise-2); color: var(--text); }
  .state.live, .state.rec { color: var(--text); }
  .name { max-width: 190px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .wrong { padding: 0 8px 0 2px; font-size: 12.5px; text-decoration: underline; color: var(--dim); }
  .clip { position: relative; display: flex; align-items: center; height: 40px; border-radius: 14px; background: var(--raise-2); color: var(--dim); transition: background 260ms var(--ease), transform 420ms var(--spring); }
  .clip.ready { background: var(--accent); color: var(--accent-ink); }
  .clip.ready:active { transform: scale(0.96); }
  .clip::after { content: ""; position: absolute; inset: 0; border-radius: inherit; box-shadow: 0 0 0 0 var(--accent); opacity: 0; pointer-events: none; }
  .clip.saved::after { animation: burst 700ms var(--ease); }
  @keyframes burst { from { opacity: 0.7; } to { opacity: 0; box-shadow: 0 0 0 22px var(--accent); } }
  .save { display: flex; align-items: center; gap: 9px; height: 100%; padding: 0 14px 0 11px; border-radius: inherit; color: inherit; font-weight: 700; white-space: nowrap; }
  .save:disabled { cursor: default; }
  svg { width: 22px; height: 22px; fill: none; stroke: currentColor; stroke-width: 2.6; stroke-linecap: round; stroke-linejoin: round; }
  svg circle { opacity: 0.28; transform: rotate(-90deg); transform-origin: center; }
  svg .fill { opacity: 1; transition: stroke-dasharray 1200ms linear; stroke-linecap: butt; }
  .tick { stroke-dasharray: 1; stroke-dashoffset: 1; opacity: 0; }
  .saved .tick { opacity: 1; stroke-dashoffset: 0; transition: stroke-dashoffset 380ms 80ms var(--ease); }
  label { position: relative; display: grid; place-items: center; align-self: stretch; width: 30px; border-left: 1px solid color-mix(in srgb, currentColor 20%, transparent); }
  label:focus-within { outline: 2px solid var(--accent-text); outline-offset: 2px; border-radius: 0 14px 14px 0; }
  select { position: absolute; inset: 0; height: 100%; min-width: 0; padding: 0; border: 0; background: none; box-shadow: none; color: transparent; cursor: pointer; }
  .act { display: grid; place-items: center; width: 40px; height: 40px; border-radius: 13px; transition: background var(--t), color var(--t), transform 420ms var(--spring); }
  .act:active { transform: scale(0.88); }
  .act.lit { color: var(--accent-text); }
  .shape { width: 16px; height: 16px; border-radius: 50%; background: var(--rec); transition: border-radius 320ms var(--ease), transform 420ms var(--spring); }
  .act.rec { background: color-mix(in srgb, var(--rec) 20%, transparent); }
  .rec .shape { border-radius: 4px; transform: scale(0.85); }
</style>
