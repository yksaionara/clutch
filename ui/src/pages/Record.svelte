<script lang="ts">
  import { onMount } from "svelte";
  import { api, thumbUrl, type Clip, type Monitor } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, clipTitle, duration, secondsLabel, relative } from "../lib/format";
  import { glide } from "../lib/motion";
  import Icon from "../components/Icon.svelte";
  import ClipLength from "../components/ClipLength.svelte";
  import AudioMixer from "../components/AudioMixer.svelte";

  let monitors = $state<Monitor[]>([]);
  let recent = $state<Clip[]>([]);


  const st = $derived(store.status);
  const s = $derived(store.settings!);
  const rec = $derived(st?.recorder);
  const recording = $derived(!!st?.state.recording_kind);
  const presets = [
    { id: "competitive", name: "Competitive", desc: "1080p60 · lightest" },
    { id: "balanced", name: "Balanced", desc: "1080p120" },
    { id: "high", name: "High", desc: "1440p60" },
    { id: "max", name: "Maximum", desc: "Native · HEVC" },
  ];

  onMount(async () => {
    const t = await api.get<{ monitors: Monitor[] }>("/api/targets");
    monitors = t.monitors;
  });
  $effect(() => {
    void store.libraryTick;
    api.get<Clip[]>("/api/clips?limit=6").then((r) => (recent = r));
  });


  async function call(path: string, body = {}) {
    try {
      await api.post(path, body);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }
</script>

<div class="page">
  <header>
    <h1>Record</h1>
    <div class="spacer"></div>
    <button class="btn" onclick={() => call("/api/pause", { paused: !st?.state.paused })}>{st?.state.paused ? "Resume capture" : "Pause capture"}</button>
  </header>

  <div class="scroll">
    <section class="hero">
      <div class="main">
        <button class="ring" class:ready={!!rec} class:busy={st?.state.saving} onclick={() => call("/api/replay/save")} disabled={!rec || st?.state.saving} title={rec ? "Save a clip" : "Ready once a game is running"}>
          <svg viewBox="0 0 100 100" aria-hidden="true"><circle cx="50" cy="50" r="46" pathLength="1" /><circle class="fill" cx="50" cy="50" r="46" pathLength="1" stroke-dasharray="{rec && st ? Math.min(1, rec.stats.buffer_secs / st.replay.seconds) : 0} 1" /></svg>
          <span class="ring-in"><Icon name="bolt" size={26} /><b>{st?.state.saving ? "Saving…" : "Clip"}</b><small>last {secondsLabel(st?.replay.seconds ?? 30)}</small></span>
        </button>
        <div class="now">
          <h2 class:rec={recording}>
            {#if st?.state.paused}Capture is paused
            {:else if recording}Recording <span class="tabular">{duration((rec?.stats.recording_secs ?? 0) * 1000)}</span>
            {:else if rec}Ready to clip{st?.state.game ? ` ${st.state.game.name}` : ""}
            {:else if st?.state.recorder_error}Recorder couldn't start
            {:else}Waiting for a game{/if}
          </h2>
          <p class="muted">
            {#if st?.state.recorder_error && !rec}<span class="err">{st.state.recorder_error}</span>
            {:else if rec}{rec.info.target} · {rec.info.width}×{rec.info.height} @ {rec.info.fps} fps · {rec.info.encoder.replace("_", " ").toUpperCase()}{rec.info.hardware ? " (GPU)" : " (CPU)"}
            {:else}Clutch starts by itself when you launch a game.{/if}
          </p>
          <div class="hero-actions">
            <button class="btn lg" class:rec={recording} onclick={() => call("/api/recording/toggle")}><Icon name="record" />{recording ? "Stop recording" : "Start recording"}{#if st?.hotkeys.toggle_recording}<kbd>{st.hotkeys.toggle_recording}</kbd>{/if}</button>
            <button class="btn lg icon" title="Screenshot {st?.hotkeys.screenshot}" aria-label="Screenshot" onclick={() => call("/api/screenshot")}><Icon name="camera" /></button>
            <button class="btn lg icon" title="Bookmark this moment {st?.hotkeys.bookmark}" aria-label="Bookmark this moment" onclick={() => call("/api/bookmark")} disabled={!rec}><Icon name="bookmark" /></button>
          </div>
        </div>
      </div>
      {#if rec}
        <div class="stats">
          <div><span>Buffer</span><b class="tabular">{rec.stats.buffer_secs.toFixed(0)}s · {bytes(rec.stats.buffer_bytes)}</b></div>
          <div><span>Frames</span><b class="tabular">{rec.stats.frames_encoded.toLocaleString()}</b></div>
          <div><span>Dropped</span><b class="tabular" class:bad={rec.stats.frames_dropped > 0}>{rec.stats.frames_dropped}</b></div>
          <div><span>Recorder RAM</span><b class="tabular">{bytes(st?.memory.working_set ?? 0)}</b></div>
          <div><span>Disk free</span><b class="tabular">{st?.disk ? bytes(st.disk.free) : "—"}</b></div>
          {#if st?.state.game}<div><span>Game</span><b>{st.state.game.name}</b></div>{/if}
        </div>
      {/if}
      {#if st?.hotkey_errors.length}
        <div class="warnbox"><Icon name="alert" />{st.hotkey_errors.join(" · ")}. Change it in Settings → Hotkeys.</div>
      {/if}
    </section>

    <div class="cols">
      <section class="card pad">
        <h3 class="section-title">Instant replay length</h3>
        <ClipLength chips value={s.replay_seconds} onchange={(v) => v && store.saveSettings({ replay_seconds: v }, true)} />
        <div class="buffer">
          <Icon name={s.replay_in_memory ? "gauge" : "folder"} size={18} />
          <div>
            <b>{s.replay_in_memory ? "Replay buffer in RAM" : "Replay buffer on disk"}</b>
            <div class="muted small">{s.replay_in_memory ? "Longer replays use more memory." : "Longer replays use disk space to keep RAM usage low."}</div>
          </div>
          {#if s.replay_in_memory}
            <button class="btn sm" disabled={recording || st?.state.saving} title="Switching restarts the replay buffer" onclick={() => store.saveSettings({ replay_in_memory: false })}>Use disk</button>
          {/if}
        </div>

        <h3 class="section-title" style="margin-top:20px">Quality</h3>
        <div class="presets">
          {#each presets as p}
            <button class="preset" class:on={s.preset === p.id} onclick={() => store.saveSettings({ preset: p.id })}>
              <b>{p.name}</b><span>{p.desc}</span>
            </button>
          {/each}
        </div>
        {#if s.preset === "custom"}<p class="hint">Custom: {s.video.resolution === "native" ? "native" : s.video.resolution + "p"} · {s.video.fps} fps · {s.video.codec.toUpperCase()} · {(s.video.bitrate_kbps / 1000).toFixed(0)} Mbps</p>{/if}

        <h3 class="section-title" style="margin-top:20px">What to capture</h3>
        <div class="seg glide" use:glide={s.capture_mode}>
          <button class:on={s.capture_mode === "monitor"} onclick={() => store.saveSettings({ capture_mode: "monitor" }, true)}><Icon name="monitor" />Game's monitor</button>
          <button class:on={s.capture_mode === "game_window"} onclick={() => store.saveSettings({ capture_mode: "game_window" }, true)}><Icon name="gamepad" />Game window only</button>
        </div>
        <label class="field">Desktop / default monitor
          <select value={s.monitor ?? ""} onchange={(e) => store.saveSettings({ monitor: (e.currentTarget as HTMLSelectElement).value || null }, true)}>
            <option value="">Primary monitor</option>
            {#each monitors as m}<option value={m.device}>{m.name}{m.primary ? " · primary" : ""}</option>{/each}
          </select>
        </label>
      </section>

      <section class="card pad">
        <div class="row">
          <h3 class="section-title" style="margin:0">Audio in your clips</h3>
          <div class="spacer"></div>
          <button class="btn sm" onclick={() => store.openSettings("audio")}><Icon name="settings" />Audio settings</button>
        </div>
        <p class="hint" style="margin-top:6px">Drag a slider to make something louder or quieter in your next clips. {#if !rec}Levels move while the recorder is running.{/if}</p>
        <AudioMixer />
      </section>
    </div>

    {#if recent.length}
      <section>
        <div class="row" style="margin-bottom:10px"><h3 class="section-title" style="margin:0">Recent</h3><div class="spacer"></div><button class="btn sm ghost" onclick={() => store.go("library")}>Open library</button></div>
        <div class="recent">
          {#each recent as c (c.id)}
            <button class="rc" data-clip={c.id} onclick={(e) => store.view(c, e.currentTarget.querySelector("img"))}>
              <img src={thumbUrl(c.id)} alt="" loading="lazy" />
              <span class="rc-t">{clipTitle(c)}</span>
              <span class="faint">{relative(c.created_at)}</span>
            </button>
          {/each}
        </div>
      </section>
    {/if}
  </div>
</div>

<style>
  .buffer {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 14px;
    padding: 12px;
    background: var(--bg-2);
    border-radius: var(--radius);
    font-size: 13px;
  }
  .buffer :global(.icon) { color: var(--accent-text); }
  .buffer > div { flex: 1; }
  .page {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  header {
    display: flex;
    align-items: center;
    padding: 22px 28px 12px;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 4px 28px 48px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .hero { padding: 14px 0 10px; }
  .main { display: flex; align-items: center; gap: 34px; }
  .ring { position: relative; flex: none; width: 168px; height: 168px; padding: 0; border: 0; border-radius: 50%; background: var(--panel); color: var(--faint); cursor: default; transition: background 320ms var(--ease), color 320ms, transform 520ms var(--spring); }
  .ring.ready { background: var(--accent); color: var(--accent-ink); cursor: pointer; }
  .ring.ready:hover { transform: scale(1.03); }
  .ring.ready:active { transform: scale(0.93); }
  .ring svg { position: absolute; inset: 7px; fill: none; stroke: currentColor; stroke-width: 4; transform: rotate(-90deg); }
  .ring svg circle { opacity: 0.2; }
  .ring svg .fill { opacity: 1; transition: stroke-dasharray 1200ms linear; }
  .ring.busy svg { animation: turn 900ms linear infinite; }
  @keyframes turn { to { transform: rotate(270deg); } }
  .ring-in { display: flex; flex-direction: column; align-items: center; gap: 2px; }
  .ring-in b { font-size: 20px; font-weight: 720; }
  .ring-in small { font-size: 12.5px; font-weight: 600; }
  .now h2 { font-size: 34px; font-weight: 700; letter-spacing: -0.03em; line-height: 1.15; }
  .now h2.rec { color: var(--rec-text); }
  .now p { margin: 8px 0 18px; font-size: 14.5px; }
  .err { color: var(--danger-text); }
  .hero-actions { display: flex; gap: 10px; flex-wrap: wrap; }
  .hero-actions kbd { margin-left: 4px; }
  .stats {
    display: flex;
    gap: 28px;
    flex-wrap: wrap;
    padding-top: 24px;
  }
  .stats div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .stats span {
    font-size: 12.5px;
    color: var(--faint);
  }
  .stats b {
    font-weight: 600;
  }
  .stats .bad {
    color: var(--warn);
  }
  .warnbox {
    display: flex;
    gap: 9px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: 10px;
    background: rgba(245, 158, 11, 0.08);
    border: 1px solid rgba(245, 158, 11, 0.3);
    color: var(--warn-text);
    font-size: 12.5px;
    margin: 10px 0;
  }
  .cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
    gap: 18px;
    align-items: start;
  }
  .pad {
    padding: 18px 20px;
  }
  .hint {
    color: var(--dim);
    font-size: 12.5px;
    margin: 10px 0 0;
    line-height: 1.55;
  }
  .presets {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .preset {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 11px 13px;
    border-radius: 12px;
    border: 1px solid var(--line);
    background: var(--bg-2);
    cursor: pointer;
    text-align: left;
    transition: all var(--t);
  }
  .preset span {
    font-size: 12px;
    color: var(--dim);
  }
  .preset:hover {
    border-color: var(--line-2);
  }
  .preset.on {
    border-color: var(--accent-line);
    background: var(--accent-soft);
  }
  .seg {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 4px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
  }
  .seg button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    height: 34px;
    border: 0;
    border-radius: 9px;
    background: none;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
    transition: color var(--t);
  }
  .seg button :global(svg) {
    width: 15px;
  }
  .seg button.on {
    color: var(--text);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 12px;
    font-size: 12px;
    color: var(--dim);
    font-weight: 560;
  }
  @media (max-width: 1150px) {
    .cols {
      grid-template-columns: minmax(0, 1fr);
    }
    .recent {
      grid-template-columns: repeat(3, minmax(0, 1fr)) !important;
    }
  }
  .recent {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: 12px;
  }
  .rc {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 0;
    border: 0;
    background: transparent;
    cursor: pointer;
    text-align: left;
    font-size: 12px;
  }
  .rc img {
    width: 100%;
    aspect-ratio: 16/9;
    object-fit: cover;
    border-radius: 10px;
    background: var(--panel-2);
    transition: transform 520ms var(--spring);
  }
  .rc:hover img { transform: translateY(-3px); }
  .rc-t {
    font-weight: 560;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
