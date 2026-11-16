<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { api, thumbUrl, type AudioApp, type AudioSource, type Clip, type Monitor } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, duration, secondsLabel, relative } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import Meter from "../components/Meter.svelte";
  import Toggle from "../components/Toggle.svelte";

  let monitors = $state<Monitor[]>([]);
  let apps = $state<AudioApp[]>([]);
  let mics = $state<{ id: string; name: string; default: boolean }[]>([]);
  let showAdd = $state(false);
  let recent = $state<Clip[]>([]);
  let fast: number | undefined;

  const st = $derived(store.status);
  const s = $derived(store.settings!);
  const rec = $derived(st?.recorder);
  const recording = $derived(!!st?.state.recording_kind);
  const lengths = [15, 30, 45, 60, 120, 300, 600, 1200];
  const presets = [
    { id: "competitive", name: "Competitive", desc: "1080p60 · lightest" },
    { id: "balanced", name: "Balanced", desc: "1080p120" },
    { id: "high", name: "High", desc: "1440p60" },
    { id: "max", name: "Maximum", desc: "Native · HEVC" },
  ];

  onMount(async () => {
    // Faster status refresh while this page is visible (live meters and counters).
    fast = window.setInterval(() => !document.hidden && store.refreshStatus(), 400);
    const [t, r] = await Promise.all([api.get<{ monitors: Monitor[] }>("/api/targets"), api.get<Clip[]>("/api/clips?limit=6")]);
    monitors = t.monitors;
    recent = r;
  });
  onDestroy(() => clearInterval(fast));

  $effect(() => {
    void store.libraryTick;
    api.get<Clip[]>("/api/clips?limit=6").then((r) => (recent = r));
  });

  async function openAdd() {
    showAdd = !showAdd;
    if (showAdd) {
      [apps, mics] = await Promise.all([api.get<AudioApp[]>("/api/audio/apps"), api.get<{ id: string; name: string; default: boolean }[]>("/api/audio/devices")]);
    }
  }

  function sources(): AudioSource[] {
    return JSON.parse(JSON.stringify(s.audio.sources));
  }

  async function saveSources(list: AudioSource[], quiet = true) {
    await store.saveSettings({ audio: { ...s.audio, sources: list } }, quiet);
  }

  async function addSource(kind: AudioSource["kind"], name: string, track: number) {
    const list = sources();
    const id = Math.random().toString(36).slice(2, 10);
    list.push({ id, name, kind, enabled: true, track, volume: 1, muted: false, noise_suppression: false });
    showAdd = false;
    await saveSources(list, false);
  }

  let volTimer: number | undefined;
  function setVolume(id: string, v: number) {
    const src = s.audio.sources.find((x) => x.id === id);
    if (src) src.volume = v;
    clearTimeout(volTimer);
    volTimer = window.setTimeout(() => saveSources(sources()), 250);
  }

  async function patchSource(id: string, patch: Partial<AudioSource>) {
    const list = sources().map((x) => (x.id === id ? { ...x, ...patch } : x));
    await saveSources(list);
  }

  async function removeSource(id: string) {
    await saveSources(sources().filter((x) => x.id !== id), false);
  }

  const statusOf = (id: string) => rec?.stats.audio.find((a) => a.id === id);
  const kindLabel = (k: AudioSource["kind"]) =>
    k.type === "game" ? "Detected game" : k.type === "system" ? "All desktop audio" : k.type === "system_except" ? `Everything except ${k.exe}` : k.type === "microphone" ? (k.device_id ? "Microphone" : "Default microphone") : k.exe;
  const hasSystem = $derived(s.audio.sources.some((x) => x.enabled && (x.kind.type === "system" || x.kind.type === "system_except")));
  const hasApp = $derived(s.audio.sources.some((x) => x.enabled && (x.kind.type === "app" || x.kind.type === "game")));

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
    <section class="hero card">
      <div class="state">
        <div class="big-dot" class:live={!!rec && !recording} class:rec={recording}></div>
        <div>
          <h2>
            {#if st?.state.paused}Capture paused
            {:else if recording}Recording · <span class="tabular">{duration((rec?.stats.recording_secs ?? 0) * 1000)}</span>
            {:else if rec}Instant replay is on
            {:else if st?.state.recorder_error}Recorder couldn't start
            {:else}Waiting for a game{/if}
          </h2>
          <div class="muted">
            {#if st?.state.recorder_error && !rec}<span class="err">{st.state.recorder_error}</span>
            {:else if rec}{rec.info.target} · {rec.info.width}×{rec.info.height} @ {rec.info.fps} fps · {rec.info.encoder.replace("_", " ").toUpperCase()}{rec.info.hardware ? " (GPU)" : " (CPU)"}
            {:else}Clutch starts the replay buffer automatically when you launch a game.{/if}
          </div>
        </div>
      </div>
      <div class="hero-actions">
        <button class="btn primary lg" onclick={() => call("/api/replay/save")} disabled={!rec}><Icon name="bolt" />Save last {secondsLabel(st?.replay.seconds ?? 30)}<kbd>{st?.hotkeys.save_replay}</kbd></button>
        <button class="btn lg" class:rec={recording} onclick={() => call("/api/recording/toggle")}><Icon name="record" />{recording ? "Stop" : "Record"}<kbd>{st?.hotkeys.toggle_recording}</kbd></button>
        <button class="btn lg icon" title="Screenshot ({st?.hotkeys.screenshot})" onclick={() => call("/api/screenshot")}><Icon name="camera" /></button>
        <button class="btn lg icon" title="Bookmark ({st?.hotkeys.bookmark})" onclick={() => call("/api/bookmark")} disabled={!rec}><Icon name="bookmark" /></button>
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
        <div class="chips">
          {#each lengths as l}
            <button class="chip" class:on={s.replay_seconds === l} onclick={() => store.saveSettings({ replay_seconds: l }, true)}>{secondsLabel(l)}</button>
          {/each}
        </div>
        <p class="hint">Clips save what already happened. Longer buffers use more disk space, not more RAM{s.replay_in_memory ? " (buffer is currently in RAM)" : ""}.</p>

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
        <div class="seg">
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
          <button class="btn sm" onclick={openAdd}><Icon name="plus" />Add source</button>
        </div>
        {#if !st?.process_loopback}
          <div class="warnbox"><Icon name="alert" />This Windows version can't isolate individual apps (needs Windows 11 or Windows 10 build 20348+). Only "All desktop audio" and microphones will work.</div>
        {/if}
        {#if hasSystem && hasApp}
          <div class="warnbox"><Icon name="info" />"All desktop audio" already includes every app. Apps you also added separately will be recorded twice.</div>
        {/if}
        {#if showAdd}
          <div class="add fade-up">
            <div class="add-group">Apps playing audio now</div>
            {#each apps as a}
              <button class="add-item" onclick={() => addSource({ type: "app", exe: a.exe }, a.name, a.name === "Discord" ? 1 : 3)}>
                <span class="dot" class:live={a.active}></span>{a.name}<span class="faint">{a.exe}</span><Meter level={a.peak} width={50} />
              </button>
            {:else}
              <div class="faint small">No apps are playing audio right now. Start the app, then reopen this list.</div>
            {/each}
            <div class="add-group">Other</div>
            <button class="add-item" onclick={() => addSource({ type: "game" }, "Game", 0)}><Icon name="gamepad" />Detected game (follows whatever you play)</button>
            <button class="add-item" onclick={() => addSource({ type: "system" }, "Desktop audio", 3)}><Icon name="volume" />All desktop audio</button>
            {#each mics as m}
              <button class="add-item" onclick={() => addSource({ type: "microphone", device_id: m.id }, m.name, 2)}><Icon name="mic" />{m.name}{m.default ? " (default)" : ""}</button>
            {/each}
          </div>
        {/if}
        <div class="sources">
          {#each s.audio.sources as src (src.id)}
            {@const live = statusOf(src.id)}
            <div class="source" class:off={!src.enabled}>
              <div class="src-top">
                <Toggle checked={src.enabled} onchange={(v) => patchSource(src.id, { enabled: v })} />
                <div class="src-name">
                  <b>{src.name}</b>
                  <span class="faint">{kindLabel(src.kind)}{#if live} · <span class:ok={live.state === "active"} class:warnt={live.state === "error" || live.state === "unsupported"}>{live.state === "active" ? "capturing" : live.detail || live.state}</span>{/if}</span>
                </div>
                <Meter level={live?.peak ?? 0} width={70} />
                <button class="btn ghost icon sm" onclick={() => patchSource(src.id, { muted: !src.muted })} title={src.muted ? "Unmute" : "Mute in recording"}><Icon name={src.muted ? "volumeX" : "volume"} /></button>
                <button class="btn ghost icon sm" onclick={() => removeSource(src.id)} title="Remove"><Icon name="x" /></button>
              </div>
              <div class="src-bottom">
                <input type="range" min="0" max="2" step="0.01" value={src.volume} oninput={(e) => setVolume(src.id, Number((e.currentTarget as HTMLInputElement).value))} />
                <span class="tabular vol">{Math.round(src.volume * 100)}%</span>
                <select value={src.track} onchange={(e) => patchSource(src.id, { track: Number((e.currentTarget as HTMLSelectElement).value) })} title="Separate track in the file">
                  {#each s.audio.tracks as t, i}<option value={i}>Track: {t}</option>{/each}
                </select>
                {#if src.kind.type === "microphone"}
                  <label class="ns" title="RNNoise noise suppression"><input type="checkbox" checked={src.noise_suppression} onchange={(e) => patchSource(src.id, { noise_suppression: (e.currentTarget as HTMLInputElement).checked })} />Noise suppression</label>
                {/if}
              </div>
            </div>
          {:else}
            <div class="faint small">No audio sources. Clips will be silent.</div>
          {/each}
        </div>
        <p class="hint">Only these sources go into clips; you still hear everything normally. Each track is also saved separately, so you can remove Discord or your mic later in the editor.</p>
      </section>
    </div>

    {#if recent.length}
      <section>
        <div class="row" style="margin-bottom:10px"><h3 class="section-title" style="margin:0">Recent</h3><div class="spacer"></div><button class="btn sm ghost" onclick={() => store.go("library")}>Open library</button></div>
        <div class="recent">
          {#each recent as c (c.id)}
            <button class="rc" onclick={() => (store.openClip = c)}>
              <img src={thumbUrl(c.id)} alt="" loading="lazy" />
              <span class="rc-t">{c.title}</span>
              <span class="faint">{relative(c.created_at)}</span>
            </button>
          {/each}
        </div>
      </section>
    {/if}
  </div>
</div>

<style>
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
    padding: 4px 28px 28px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .hero {
    padding: 22px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    background: linear-gradient(135deg, rgba(139, 92, 246, 0.09), rgba(6, 182, 212, 0.04) 60%), var(--panel);
  }
  .state {
    display: flex;
    gap: 16px;
    align-items: center;
  }
  .big-dot {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--faint);
    flex: none;
  }
  .big-dot.live {
    background: var(--ok);
    box-shadow: 0 0 0 6px rgba(34, 197, 94, 0.15);
  }
  .big-dot.rec {
    background: var(--rec);
    box-shadow: 0 0 0 6px rgba(255, 59, 92, 0.18);
    animation: pulse 1.4s infinite;
  }
  .err {
    color: #fca5a5;
  }
  .hero-actions {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }
  .hero-actions kbd {
    margin-left: 4px;
    background: rgba(0, 0, 0, 0.25);
    border-color: rgba(255, 255, 255, 0.15);
    color: inherit;
  }
  .stats {
    display: flex;
    gap: 28px;
    flex-wrap: wrap;
    padding-top: 14px;
    border-top: 1px solid var(--line);
  }
  .stats div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .stats span {
    font-size: 11.5px;
    color: var(--faint);
    text-transform: uppercase;
    letter-spacing: 0.06em;
    font-weight: 600;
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
    color: #fde68a;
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
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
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
    border-color: rgba(139, 92, 246, 0.6);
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
    background: transparent;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
  }
  .seg button :global(svg) {
    width: 15px;
  }
  .seg button.on {
    background: var(--raise);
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
  .add {
    margin: 12px 0 4px;
    padding: 8px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 300px;
    overflow-y: auto;
  }
  .add-group {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: var(--faint);
    font-weight: 650;
    padding: 8px 8px 4px;
  }
  .add-item {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 8px 10px;
    border-radius: 8px;
    border: 0;
    background: transparent;
    cursor: pointer;
    text-align: left;
  }
  .add-item:hover {
    background: var(--raise);
  }
  .add-item :global(.icon) {
    width: 15px;
  }
  .add-item .faint {
    font-size: 12px;
    flex: 1;
  }
  .sources {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 14px;
  }
  .source {
    padding: 12px 12px 10px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    transition: opacity var(--t);
  }
  .source.off {
    opacity: 0.55;
  }
  .src-top {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .src-name {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .src-name span {
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ok {
    color: #6ee7a0;
  }
  .warnt {
    color: #fcd34d;
  }
  .src-bottom {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 10px;
    margin-top: 10px;
  }
  .src-bottom input[type="range"] {
    flex: 1;
    min-width: 120px;
    accent-color: var(--accent);
  }
  .vol {
    width: 40px;
    font-size: 12px;
    color: var(--dim);
  }
  .src-bottom select {
    width: 160px;
    height: 30px;
    padding: 4px 28px 4px 9px;
    font-size: 12.5px;
  }
  .ns {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--dim);
    white-space: nowrap;
  }
  .small {
    font-size: 12.5px;
    padding: 6px 8px;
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
    border: 1px solid var(--line);
    background: var(--panel-2);
  }
  .rc-t {
    font-weight: 560;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
