<script lang="ts">
  import { onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type AudioApp, type AudioMode, type AudioSource, type GameProfile, type MicDevice, type UpdateInfo } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, secondsLabel } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import Toggle from "../components/Toggle.svelte";
  import Row from "../components/Row.svelte";
  import HotkeyInput from "../components/HotkeyInput.svelte";
  import type { IconName } from "../lib/icons";

  const s = $derived(store.settings!);
  type Item = { id: string; label: string; icon: IconName; desc: string; keys: string };
  const groups: { title: string; items: Item[] }[] = [
    {
      title: "Recording",
      items: [
        { id: "hotkeys", label: "Capture Hotkeys", icon: "scissors", desc: "Customize hotkeys for clipping, recording, screenshots, bookmarks, and voice clipping.", keys: "hotkey key bind clip bookmark screenshot voice f8 f9 shortcut" },
        { id: "recorder", label: "Recorder Settings", icon: "play", desc: "Decide when and how Clutch captures your gameplay.", keys: "replay buffer mode session automatic length record off desktop games only" },
        { id: "quality", label: "Quality", icon: "sparkle", desc: "Manage your recording resolution, frames per second, bitrate and more.", keys: "resolution fps frame rate bitrate codec encoder gpu nvenc preset h264 hevc av1" },
        { id: "audio", label: "Audio", icon: "headphones", desc: "Pick which apps end up in your clips and set up your microphone.", keys: "microphone mic headset webcam discord spotify browser game sound pc audio noise push to talk tracks volume" },
        { id: "screen", label: "Screen Recording", icon: "monitor", desc: "Choose the monitor Clutch records and how it captures your game.", keys: "monitor display window cursor mouse capture" },
        { id: "games", label: "Custom Game Settings", icon: "gamepad", desc: "Give a game its own quality, replay length or capture mode, or make Clutch ignore an app.", keys: "profile game add detect" },
        { id: "autoclip", label: "Auto Clipping", icon: "bolt", desc: "Save highlights automatically from official game integrations.", keys: "auto clip cs2 counter strike league kills ace" },
      ],
    },
    {
      title: "Cloud & Storage",
      items: [
        { id: "uploads", label: "Uploads", icon: "cloudUp", desc: "Share links and sending clips to your phone.", keys: "cloud link worker share phone upload" },
        { id: "storage", label: "PC Storage", icon: "folder", desc: "Choose where Clutch stores your clips and how it should use space on your PC.", keys: "folder disk space cleanup delete limit location" },
      ],
    },
    {
      title: "App Settings",
      items: [
        { id: "sounds", label: "Sound Alerts", icon: "music", desc: "The sounds you hear from Clutch when you clip.", keys: "sound alert chime" },
        { id: "notifications", label: "Notifications & Overlay", icon: "bell", desc: "What Clutch shows you when a clip is saved.", keys: "notification toast overlay" },
        { id: "windows", label: "Windows OS Settings", icon: "windows", desc: "Tweak how Clutch works with Windows.", keys: "startup windows update exit quit" },
        { id: "performance", label: "Performance", icon: "gauge", desc: "Keep your FPS high while Clutch records.", keys: "competitive performance fps lag" },
        { id: "advanced", label: "Advanced", icon: "invader", desc: "Watch your step there, adventurer! Here be dragons.", keys: "advanced buffer ram disk logs data encoder hardware" },
      ],
    },
  ];
  const items = groups.flatMap((g) => g.items);
  let query = $state("");
  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return groups;
    return groups.map((g) => ({ ...g, items: g.items.filter((i) => (i.label + " " + i.keys + " " + i.desc).toLowerCase().includes(q)) })).filter((g) => g.items.length);
  });
  const current = $derived(items.find((i) => i.id === store.settingsTab) ?? items[0]);

  const save = (patch: Record<string, unknown>) => store.saveSettings(patch, true);
  const saveVideo = (patch: Record<string, unknown>) => save({ preset: "custom", video: { ...s.video, ...patch } });
  const val = (e: Event) => (e.currentTarget as HTMLInputElement | HTMLSelectElement).value;

  // ---------------------------------------------------------------- audio
  let apps = $state<AudioApp[]>([]);
  let mics = $state<MicDevice[]>([]);
  let activeMic = $state<MicDevice | null>(null);
  let showAddApp = $state(false);
  const PRESET_APPS = [
    { exe: "Discord.exe", name: "Discord", track: 1 },
    { exe: "Spotify.exe", name: "Spotify", track: 3 },
  ];
  const BROWSERS = [
    { exe: "chrome.exe", name: "Google Chrome" },
    { exe: "msedge.exe", name: "Microsoft Edge" },
    { exe: "firefox.exe", name: "Firefox" },
    { exe: "opera.exe", name: "Opera / Opera GX" },
    { exe: "brave.exe", name: "Brave" },
  ];

  async function loadAudio() {
    [mics, activeMic] = await Promise.all([api.get<MicDevice[]>("/api/audio/devices"), api.get<MicDevice | null>("/api/audio/microphone")]);
  }
  async function loadApps() {
    apps = await api.get<AudioApp[]>("/api/audio/apps");
  }

  const sources = (): AudioSource[] => JSON.parse(JSON.stringify(s.audio.sources));
  const saveSources = (list: AudioSource[]) => save({ audio: { ...s.audio, sources: list } });
  const newId = () => Math.random().toString(36).slice(2, 10);
  const mic = $derived(s.audio.sources.find((x) => x.kind.type === "microphone"));
  const gameSrc = $derived(s.audio.sources.find((x) => x.kind.type === "game"));
  const pcSrc = $derived(s.audio.sources.find((x) => x.kind.type === "system" || x.kind.type === "system_except"));
  const appSources = $derived(s.audio.sources.filter((x) => x.kind.type === "app"));
  const appRows = $derived.by(() => {
    const rows: { exe: string; name: string; src: AudioSource | undefined; preset: boolean }[] = PRESET_APPS.map((p) => ({ exe: p.exe, name: p.name, src: appSources.find((a) => a.kind.type === "app" && a.kind.exe.toLowerCase() === p.exe.toLowerCase()), preset: true }));
    for (const a of appSources) {
      if (a.kind.type === "app" && !rows.some((r) => r.exe.toLowerCase() === (a.kind as { exe: string }).exe.toLowerCase())) rows.push({ exe: a.kind.exe, name: a.name, src: a, preset: false });
    }
    return rows;
  });
  const mode = $derived<AudioMode>(s.audio.mode ?? "apps");

  function setMode(m: AudioMode) {
    const list = sources();
    if (m === "all" && !list.some((x) => x.kind.type === "system" || x.kind.type === "system_except")) list.push({ id: "pc-audio", name: "PC audio", kind: { type: "system" }, enabled: true, track: 0, volume: 1, muted: false, noise_suppression: false });
    if (m !== "all" && !list.some((x) => x.kind.type === "game")) list.push({ id: "game", name: "Game", kind: { type: "game" }, enabled: true, track: 0, volume: 1, muted: false, noise_suppression: false });
    for (const x of list) if (m === "all" && (x.kind.type === "system" || x.kind.type === "system_except")) x.enabled = true;
    for (const x of list) if (m !== "all" && x.kind.type === "game") x.enabled = true;
    save({ audio: { ...s.audio, mode: m, sources: list } });
  }

  function patchSource(id: string, patch: Partial<AudioSource>) {
    saveSources(sources().map((x) => (x.id === id ? { ...x, ...patch } : x)));
  }

  function toggleApp(exe: string, name: string, on: boolean) {
    const list = sources();
    const existing = list.find((x) => x.kind.type === "app" && x.kind.exe.toLowerCase() === exe.toLowerCase());
    if (existing) existing.enabled = on;
    else list.push({ id: newId(), name, kind: { type: "app", exe }, enabled: on, track: PRESET_APPS.find((p) => p.exe === exe)?.track ?? 3, volume: 1, muted: false, noise_suppression: false });
    saveSources(list);
  }

  function addApp(exe: string, name: string) {
    showAddApp = false;
    toggleApp(exe, name, true);
  }

  function removeSource(id: string) {
    saveSources(sources().filter((x) => x.id !== id));
  }

  function setExclude(exe: string) {
    const list = sources();
    const pc = list.find((x) => x.kind.type === "system" || x.kind.type === "system_except");
    if (pc) pc.kind = exe ? { type: "system_except", exe } : { type: "system" };
    saveSources(list);
  }

  function setMicDevice(id: string) {
    const list = sources();
    const m = list.find((x) => x.kind.type === "microphone");
    const kind = { type: "microphone" as const, device_id: id || null };
    if (m) m.kind = kind;
    else list.push({ id: "mic", name: "Microphone", kind, enabled: true, track: 2, volume: 1, muted: false, noise_suppression: false });
    saveSources(list);
    setTimeout(loadAudio, 400);
  }

  let volTimer: number | undefined;
  function setVolume(id: string, v: number) {
    const src = s.audio.sources.find((x) => x.id === id);
    if (src) src.volume = v;
    clearTimeout(volTimer);
    volTimer = window.setTimeout(() => saveSources(sources()), 300);
  }

  const micLabel = (d: MicDevice) => d.name + (d.kind === "webcam" ? "  (webcam, not recommended)" : d.kind === "virtual" ? "  (virtual)" : d.kind === "headset" ? "  (headset)" : "") + (d.default ? "  · Windows default" : "");

  // Mic test with a level history (bars)
  let micTesting = $state(false);
  let levels = $state<number[]>(Array(64).fill(0));
  let micTimer: number | undefined;
  async function toggleMic() {
    micTesting = !micTesting;
    const dev = mic && mic.kind.type === "microphone" ? mic.kind.device_id ?? activeMic?.id ?? null : activeMic?.id ?? null;
    await api.post("/api/audio/mic-test", { on: micTesting, device_id: dev });
    clearInterval(micTimer);
    if (micTesting)
      micTimer = window.setInterval(async () => {
        const l = (await api.get<{ level: number }>("/api/audio/mic-level")).level;
        const db = l <= 0.001 ? 0 : Math.max(0, Math.min(1, (20 * Math.log10(l) + 60) / 60));
        levels = [...levels.slice(1), db];
      }, 80);
    else levels = Array(64).fill(0);
  }
  onDestroy(() => {
    clearInterval(micTimer);
    if (micTesting) api.post("/api/audio/mic-test", { on: false });
  });

  // ---------------------------------------------------------------- recorder / quality / screen
  const recMode = $derived(!s.replay_enabled && !s.auto_record_sessions ? "off" : s.auto_record_sessions ? "session" : "manual");
  function setRecMode(m: string) {
    if (m === "off") save({ replay_enabled: false, auto_record_sessions: false });
    else if (m === "session") save({ replay_enabled: true, auto_record_sessions: true });
    else save({ replay_enabled: true, auto_record_sessions: false });
  }
  const lengths = [15, 30, 45, 60, 120, 180, 300, 600, 1200];
  const presets = [
    { id: "competitive", name: "Competitive", desc: "Lightest on FPS", spec: "1080p 60 FPS" },
    { id: "balanced", name: "Standard", desc: "Smooth motion", spec: "1080p 120 FPS" },
    { id: "high", name: "High Quality", desc: "Crisp details", spec: "1440p 60 FPS" },
    { id: "max", name: "Maximum", desc: "Native resolution, HEVC", spec: "Native 60 FPS" },
    { id: "custom", name: "Custom", desc: "Customize your own settings", spec: "" },
  ];
  const resolutions = [
    ["native", "Native"],
    ["720", "Medium (720p)"],
    ["1080", "High (1080p)"],
    ["1440", "Very high (1440p)"],
    ["2160", "Ultra (4K)"],
  ];
  const bitrates = [8, 10, 15, 20, 30, 40, 50, 75, 100, 150];
  let monitors = $state<{ device: string; name: string; primary: boolean; width: number; height: number; refresh_hz: number }[]>([]);
  let encoders = $state<any>(null);
  let detecting = $state(false);
  async function detect() {
    detecting = true;
    encoders = await api.get("/api/encoders");
    detecting = false;
  }

  // ---------------------------------------------------------------- games
  let windows = $state<{ exe: string; title: string }[]>([]);
  async function loadWindows() {
    const t = await api.get<{ windows: { exe: string; title: string }[]; monitors: typeof monitors }>("/api/targets");
    windows = t.windows.filter((w, i, a) => w.exe && a.findIndex((x) => x.exe === w.exe) === i);
    monitors = t.monitors;
  }
  const profiles = (): GameProfile[] => JSON.parse(JSON.stringify(s.game_profiles));
  function addProfile(exe: string, name: string) {
    if (!exe || s.game_profiles.some((p) => p.exe.toLowerCase() === exe.toLowerCase())) return;
    save({ game_profiles: [...profiles(), { exe, name: name || exe.replace(/\.exe$/i, ""), auto_record: false, preset: "", capture_mode: null, replay_seconds: null, enabled: true }] });
  }
  function patchProfile(exe: string, patch: Partial<GameProfile>) {
    save({ game_profiles: profiles().map((p) => (p.exe === exe ? { ...p, ...patch } : p)) });
  }

  // ---------------------------------------------------------------- storage
  let usage = $state<any>(null);
  async function loadUsage() {
    usage = await api.get("/api/storage");
  }
  async function pickFolder(field: "clips_dir" | "buffer_dir") {
    const dir = (await open({ directory: true, title: field === "clips_dir" ? "Choose where clips are saved" : "Choose the replay buffer folder" })) as string | null;
    if (dir) save({ [field]: dir });
  }
  let confirmClean = $state(false);
  async function cleanNow() {
    const r = await api.post<{ deleted: number }>("/api/storage/cleanup");
    store.toast(`Deleted ${r.deleted} old clip${r.deleted === 1 ? "" : "s"}`, "ok");
    confirmClean = false;
    loadUsage();
  }
  const limitValue = $derived(s.auto_cleanup ? String(s.max_storage_gb) : "0");
  function setLimit(v: string) {
    const gb = Number(v);
    save(gb > 0 ? { auto_cleanup: true, max_storage_gb: gb } : { auto_cleanup: false });
  }

  // ---------------------------------------------------------------- uploads
  let token = $state("");
  let testing = $state(false);
  async function testCloud() {
    testing = true;
    try {
      const r = await api.post<any>("/api/cloud/test", { endpoint: s.cloud.endpoint, token: token || undefined });
      store.toast(`Connected to ${r.name ?? "share worker"}${r.version ? " v" + r.version : ""}`, "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    testing = false;
  }
  async function saveToken() {
    if (!token) return;
    await save({ cloud: { ...s.cloud, token } });
    token = "";
    store.toast("Token saved (encrypted with your Windows account)", "ok");
  }

  // ---------------------------------------------------------------- updates
  let update = $state<UpdateInfo | null>(null);
  let checking = $state(false);
  async function checkUpdate() {
    checking = true;
    try {
      update = await api.get<UpdateInfo>("/api/update");
      if (!update.available) store.toast(`You're on the latest version (${update.current})`, "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    checking = false;
  }
  async function installUpdate() {
    try {
      await api.post("/api/update/install");
      store.toast("Installing update… Clutch will restart.", "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  $effect(() => {
    const t = store.settingsTab;
    if (t === "storage") loadUsage();
    if (t === "games" || t === "screen") loadWindows();
    if (t === "audio") loadAudio();
  });
</script>

<div class="page">
  <nav class="side">
    <label class="search"><input type="search" placeholder="Search Settings" bind:value={query} /></label>
    <div class="side-scroll">
      {#each shown as g}
        <div class="group">{g.title}</div>
        {#each g.items as it}
          <button class:on={store.settingsTab === it.id} onclick={() => (store.settingsTab = it.id)}>{it.label}</button>
        {/each}
      {:else}
        <p class="faint small pad">No settings match “{query}”.</p>
      {/each}
    </div>
    <div class="side-foot faint">Clutch {store.status?.version ?? ""}<br />Open source · no ads · no watermark</div>
  </nav>

  <div class="content">
    {#key current.id}
      <div class="inner fade-up">
        <header class="hero">
          <div class="hero-icon"><Icon name={current.icon} size={56} /></div>
          <h1>{current.label}</h1>
          <p>{current.desc}</p>
        </header>

        {#if current.id === "hotkeys"}
          {#if store.status?.hotkey_errors.length}
            <div class="warn"><Icon name="alert" /><div>{#each store.status.hotkey_errors as e}<div>{e}</div>{/each}</div></div>
          {/if}
          <div class="scard">
            <div class="scard-head"><h3>Hotkeys</h3><div class="spacer"></div><button class="link-btn plain" onclick={() => save({ hotkeys: { ...s.hotkeys, extra_replays: [...s.hotkeys.extra_replays, { key: "", seconds: 300 }] } })}><Icon name="plus" size={15} />Add Hotkey</button></div>
            <div class="hk-row">
              <span class="hk-ic" style="color:var(--accent)"><Icon name="scissors" size={16} /></span>
              <div class="hk-text"><b>Clip</b><span>Save the previous moment of gameplay</span></div>
              <HotkeyInput value={s.hotkeys.save_replay} onchange={(v) => save({ hotkeys: { ...s.hotkeys, save_replay: v } })} />
              <select class="len" value={s.replay_seconds} onchange={(e) => save({ replay_seconds: Number(val(e)) })}>
                {#each lengths as l}<option value={l}>{secondsLabel(l)}</option>{/each}
                {#if !lengths.includes(s.replay_seconds)}<option value={s.replay_seconds}>{secondsLabel(s.replay_seconds)}</option>{/if}
              </select>
            </div>
            {#each s.hotkeys.extra_replays as x, i}
              <div class="hk-row">
                <span class="hk-ic" style="color:var(--accent)"><Icon name="scissors" size={16} /></span>
                <div class="hk-text"><b>Clip ({secondsLabel(x.seconds)})</b><span>A second clip length on its own key</span></div>
                <HotkeyInput value={x.key} onchange={(v) => { const l = [...s.hotkeys.extra_replays]; l[i] = { ...x, key: v }; save({ hotkeys: { ...s.hotkeys, extra_replays: l } }); }} />
                <select class="len" value={x.seconds} onchange={(e) => { const l = [...s.hotkeys.extra_replays]; l[i] = { ...x, seconds: Number(val(e)) }; save({ hotkeys: { ...s.hotkeys, extra_replays: l } }); }}>
                  {#each lengths as l}<option value={l}>{secondsLabel(l)}</option>{/each}
                  {#if !lengths.includes(x.seconds)}<option value={x.seconds}>{secondsLabel(x.seconds)}</option>{/if}
                </select>
                <button class="btn ghost icon sm" title="Remove" onclick={() => save({ hotkeys: { ...s.hotkeys, extra_replays: s.hotkeys.extra_replays.filter((_, j) => j !== i) } })}><Icon name="x" /></button>
              </div>
            {/each}
            <div class="hk-row">
              <span class="hk-ic" style="color:#4ade80"><Icon name="record" size={16} /></span>
              <div class="hk-text"><b>Start/Stop long recording</b><span>Start or stop a full recording of your gameplay</span></div>
              <HotkeyInput value={s.hotkeys.toggle_recording} onchange={(v) => save({ hotkeys: { ...s.hotkeys, toggle_recording: v } })} />
            </div>
            <div class="hk-row">
              <span class="hk-ic" style="color:#a78bfa"><Icon name="bookmark" size={16} /></span>
              <div class="hk-text"><b>Bookmark</b><span>Add a bookmark to your current recording or replay</span></div>
              <HotkeyInput value={s.hotkeys.bookmark} onchange={(v) => save({ hotkeys: { ...s.hotkeys, bookmark: v } })} />
            </div>
            <div class="hk-row">
              <span class="hk-ic" style="color:#60a5fa"><Icon name="camera" size={16} /></span>
              <div class="hk-text"><b>Screenshot</b><span>Capture an instant screenshot of your game</span></div>
              <HotkeyInput value={s.hotkeys.screenshot} onchange={(v) => save({ hotkeys: { ...s.hotkeys, screenshot: v } })} />
            </div>
            <p class="faint small foot-note">Hotkeys are registered with Windows directly (no keyboard hooks), so they add zero input latency and work in every game.</p>
          </div>

          <div class="scard">
            <div class="scard-head"><h3>Voice Clipping</h3></div>
            <Row label="Voice Clipping" hint="Say your phrase to save a clip. Uses the offline Windows speech recognizer, so nothing leaves your PC. Nothing runs while it's off.">
              <Toggle checked={s.voice_clip} onchange={(v) => save({ voice_clip: v })} />
            </Row>
            <Row label="Voice trigger phrase" hint="The full phrase that triggers a clip.">
              <input value={s.voice_phrase} style="width:220px" onchange={(e) => save({ voice_phrase: val(e) })} disabled={!s.voice_clip} />
            </Row>
          </div>
        {:else if current.id === "recorder"}
          <div class="scard">
            <div class="scard-head"><h3>Recording Mode</h3></div>
            <div class="radios">
              <label class="radio-row"><input class="radio" type="radio" name="rm" checked={recMode === "manual"} onchange={() => setRecMode("manual")} /><div><b>Manual capture</b><span>Use hotkeys to capture clips and more</span></div></label>
              <label class="radio-row"><input class="radio" type="radio" name="rm" checked={recMode === "session"} onchange={() => setRecMode("session")} /><div><b>Automatically record entire game session</b><span>Clutch starts a recording as soon as you open your game (hotkeys still work). Uses more disk space.</span></div></label>
              <label class="radio-row"><input class="radio" type="radio" name="rm" checked={recMode === "off"} onchange={() => setRecMode("off")} /><div><b>Recording off</b><span>Turns off all recording; you won't be able to capture anything</span></div></label>
            </div>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Instant Replay</h3></div>
            <Row label="When to keep the replay buffer running" hint="“Only while gaming” has zero recording overhead on the desktop.">
              <select value={s.replay_mode} onchange={(e) => save({ replay_mode: val(e) })} style="width:240px">
                <option value="games_only">Only while a game is running</option>
                <option value="always">Always (desktop too)</option>
              </select>
            </Row>
            <Row label="Clip length" hint="How much of what already happened a clip saves. 5 seconds to 60 minutes.">
              <select value={lengths.includes(s.replay_seconds) ? s.replay_seconds : -1} onchange={(e) => Number(val(e)) > 0 && save({ replay_seconds: Number(val(e)) })} style="width:140px">
                {#each lengths as l}<option value={l}>{secondsLabel(l)}</option>{/each}
                <option value={-1}>Custom…</option>
              </select>
              <input type="number" min="5" max="3600" value={s.replay_seconds} onchange={(e) => save({ replay_seconds: Number(val(e)) })} style="width:84px" title="Seconds" />
              <span class="muted small">sec</span>
            </Row>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Game Detection</h3></div>
            <Row label="Detect unknown fullscreen games" hint="Treat any fullscreen app (except browsers, video players and similar) as a game.">
              <Toggle checked={s.detect_unknown_fullscreen} onchange={(v) => save({ detect_unknown_fullscreen: v })} />
            </Row>
            <Row label="Add New Game" hint="Playing a game Clutch didn't detect? Add it so Clutch records it.">
              <button class="btn" onclick={() => (store.settingsTab = "games")}>Add Game</button>
            </Row>
          </div>
        {:else if current.id === "quality"}
          <div class="scard">
            <div class="scard-head"><h3>Recording Quality</h3></div>
            <div class="q-intro"><b>Quality</b><span>Higher settings use more resources. If your game stutters, try a lower preset.</span></div>
            <div class="presets">
              {#each presets as p}
                <button class="preset" class:on={s.preset === p.id} onclick={() => save({ preset: p.id })}>
                  <div class="row"><b>{p.name}</b><div class="spacer"></div>{#if s.preset === p.id}<Icon name="check" size={16} />{/if}</div>
                  <span>{p.desc}</span>{#if p.spec}<span>{p.spec}</span>{/if}
                </button>
              {/each}
            </div>
            <div class="qgrid">
              <label>Resolution<select value={s.video.resolution} onchange={(e) => saveVideo({ resolution: val(e) })}>{#each resolutions as [v, l]}<option value={v}>{l}</option>{/each}{#if !resolutions.some(([v]) => v === s.video.resolution)}<option value={s.video.resolution}>{s.video.resolution}</option>{/if}</select></label>
              <label>FPS<select value={s.video.fps} onchange={(e) => saveVideo({ fps: Number(val(e)) })}>{#each [30, 60, 120, 144, 165, 240] as f}<option value={f}>{f}</option>{/each}{#if ![30, 60, 120, 144, 165, 240].includes(s.video.fps)}<option value={s.video.fps}>{s.video.fps}</option>{/if}</select></label>
              <label>Bitrate<select value={Math.round(s.video.bitrate_kbps / 1000)} onchange={(e) => saveVideo({ bitrate_kbps: Number(val(e)) * 1000 })}>{#each bitrates as b}<option value={b}>{b}M</option>{/each}{#if !bitrates.includes(Math.round(s.video.bitrate_kbps / 1000))}<option value={Math.round(s.video.bitrate_kbps / 1000)}>{Math.round(s.video.bitrate_kbps / 1000)}M</option>{/if}</select></label>
              <label>Video Encoder<select value={s.video.backend} onchange={(e) => saveVideo({ backend: val(e) })}><option value="auto">GPU (auto)</option><option value="nvenc">NVIDIA NVENC</option><option value="amf">AMD AMF</option><option value="qsv">Intel Quick Sync</option><option value="mf">Media Foundation</option><option value="software">CPU (software)</option></select></label>
              <label>Codec<select value={s.video.codec} onchange={(e) => saveVideo({ codec: val(e) })}><option value="h264">H264</option><option value="hevc">H265</option><option value="av1">AV1</option></select></label>
              <label>Encoder speed<select value={s.video.speed} onchange={(e) => saveVideo({ speed: val(e) })}><option value="fastest">Fastest</option><option value="fast">Fast</option><option value="balanced">Balanced</option><option value="quality">Quality</option><option value="best">Best</option></select></label>
              <label>Rate control<select value={s.video.rate_control} onchange={(e) => saveVideo({ rate_control: val(e) })}><option value="vbr">Variable (VBR)</option><option value="cbr">Constant (CBR)</option><option value="cqp">Constant quality</option></select></label>
            </div>
            {#if s.video.fps > 144 || s.video.bitrate_kbps > 50000}
              <div class="psst">
                <b>Hey, psst!</b> Your selected quality options are heavy: {s.video.fps} FPS, {Math.round(s.video.bitrate_kbps / 1000)}M bitrate
                <ul>
                  <li>Unless you have a high-end machine, your clips may be choppy</li>
                  <li>Bigger files take longer to post and use more disk space</li>
                  <li>Higher settings don't always mean better clips. A smooth 1080p clip beats a choppy 1440p one.</li>
                </ul>
              </div>
            {/if}
            <p class="small muted">H264 plays everywhere (Discord, iPhone, browsers). H265/AV1 give smaller files at the same quality.</p>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Hardware Check</h3></div>
            <Row label="Detect encoders" hint={encoders?.recommendation ?? "See which hardware encoders work on this PC."}>
              <button class="btn" onclick={detect} disabled={detecting}>{detecting ? "Detecting…" : "Detect"}</button>
            </Row>
            {#if encoders?.encoders?.length}
              <div class="enc">{#each encoders.encoders as e}<span class="badge ok">{e.name}</span>{/each}<span class="faint small">on {encoders.gpu?.name}</span></div>
            {/if}
          </div>
        {:else if current.id === "audio"}
          {#if !store.status?.process_loopback}
            <div class="warn"><Icon name="alert" />This Windows version can't record individual apps (needs Windows 11 or Windows 10 build 20348+). Use “All PC audio”.</div>
          {/if}
          <div class="scard">
            <div class="scard-head"><h3>Recording Audio</h3></div>
            <Row label="Audio Processes" hint="Choose what ends up in your clips. You still hear everything normally.">
              <select value={mode} onchange={(e) => setMode(val(e) as AudioMode)} style="width:260px">
                <option value="apps">Game + apps you pick</option>
                <option value="game">Game only</option>
                <option value="all">All PC audio</option>
                {#if mode === "custom"}<option value="custom">Custom (advanced)</option>{/if}
              </select>
            </Row>
            <div class="mixer">
              {#if mic}
                <div class="mix-row">
                  <input class="check" type="checkbox" checked={mic.enabled} onchange={(e) => patchSource(mic.id, { enabled: (e.currentTarget as HTMLInputElement).checked })} />
                  <Icon name="mic" size={18} />
                  <div class="mix-name"><b>Microphone</b><span>{activeMic ? activeMic.name : "No microphone found"}</span></div>
                  <input class="slider" type="range" min="0" max="2" step="0.01" value={mic.volume} style="--pct:{(mic.volume / 2) * 100}%" oninput={(e) => setVolume(mic.id, Number(val(e)))} />
                  <span class="pct tabular">{Math.round(mic.volume * 100)}%</span>
                </div>
              {/if}
              {#if mode === "all"}
                <div class="mix-row">
                  <input class="check" type="checkbox" checked={pcSrc?.enabled ?? true} onchange={(e) => pcSrc && patchSource(pcSrc.id, { enabled: (e.currentTarget as HTMLInputElement).checked })} />
                  <Icon name="headphones" size={18} />
                  <div class="mix-name"><b>PC Audio</b><span>Everything your PC plays</span></div>
                  {#if pcSrc}
                    <input class="slider" type="range" min="0" max="2" step="0.01" value={pcSrc.volume} style="--pct:{(pcSrc.volume / 2) * 100}%" oninput={(e) => setVolume(pcSrc.id, Number(val(e)))} />
                    <span class="pct tabular">{Math.round(pcSrc.volume * 100)}%</span>
                  {/if}
                </div>
                <div class="mix-sub">
                  <span class="muted small">Leave one app out</span>
                  <select style="width:220px" value={pcSrc?.kind.type === "system_except" ? pcSrc.kind.exe : ""} onchange={(e) => setExclude(val(e))}>
                    <option value="">Nothing (record everything)</option>
                    {#each [...PRESET_APPS, ...BROWSERS] as a}<option value={a.exe}>{a.name}</option>{/each}
                    {#if pcSrc?.kind.type === "system_except" && ![...PRESET_APPS, ...BROWSERS].some((a) => pcSrc?.kind.type === "system_except" && a.exe === pcSrc.kind.exe)}<option value={pcSrc.kind.exe}>{pcSrc.kind.exe}</option>{/if}
                  </select>
                </div>
              {:else}
                {#if gameSrc}
                  <div class="mix-row">
                    <input class="check" type="checkbox" checked={gameSrc.enabled} onchange={(e) => patchSource(gameSrc.id, { enabled: (e.currentTarget as HTMLInputElement).checked })} />
                    <Icon name="gamepad" size={18} />
                    <div class="mix-name"><b>Game</b><span>{store.status?.state.game?.name ?? "Whatever game you're playing"}</span></div>
                    <input class="slider" type="range" min="0" max="2" step="0.01" value={gameSrc.volume} style="--pct:{(gameSrc.volume / 2) * 100}%" oninput={(e) => setVolume(gameSrc.id, Number(val(e)))} />
                    <span class="pct tabular">{Math.round(gameSrc.volume * 100)}%</span>
                  </div>
                {/if}
                {#if mode === "apps"}
                  {#each appRows as r (r.exe)}
                    <div class="mix-row">
                      <input class="check" type="checkbox" checked={!!r.src?.enabled} onchange={(e) => toggleApp(r.exe, r.name, (e.currentTarget as HTMLInputElement).checked)} />
                      <Icon name={r.exe.toLowerCase() === "spotify.exe" ? "music" : r.exe.toLowerCase().startsWith("discord") ? "users" : "globe"} size={18} />
                      <div class="mix-name"><b>{r.name}</b><span>{r.src?.enabled ? "Recorded in your clips" : "Not recorded"}</span></div>
                      {#if r.src}
                        <input class="slider" type="range" min="0" max="2" step="0.01" value={r.src.volume} disabled={!r.src.enabled} style="--pct:{(r.src.volume / 2) * 100}%" oninput={(e) => setVolume(r.src!.id, Number(val(e)))} />
                        <span class="pct tabular">{Math.round(r.src.volume * 100)}%</span>
                      {:else}
                        <span class="slider-space"></span>
                      {/if}
                      {#if !r.preset && r.src}<button class="btn ghost icon sm" title="Remove" onclick={() => removeSource(r.src!.id)}><Icon name="x" /></button>{/if}
                    </div>
                  {/each}
                  <div class="mix-sub">
                    <button class="btn sm" onclick={() => ((showAddApp = !showAddApp), showAddApp && loadApps())}><Icon name="plus" />Add another app</button>
                  </div>
                  {#if showAddApp}
                    <div class="addlist fade-up">
                      <div class="group-s">Playing audio now</div>
                      {#each apps.filter((a) => !appRows.some((r) => r.exe.toLowerCase() === a.exe.toLowerCase())) as a}
                        <button class="add-item" onclick={() => addApp(a.exe, a.name)}><span class="dot" class:live={a.active}></span>{a.name}<span class="faint small">{a.exe}</span></button>
                      {:else}
                        <div class="faint small pad">No other apps are playing audio right now.</div>
                      {/each}
                      <div class="group-s">Browsers</div>
                      {#each BROWSERS.filter((b) => !appRows.some((r) => r.exe.toLowerCase() === b.exe)) as b}
                        <button class="add-item" onclick={() => addApp(b.exe, b.name)}><Icon name="globe" size={14} />{b.name}</button>
                      {/each}
                    </div>
                  {/if}
                {/if}
              {/if}
            </div>
          </div>

          <div class="scard">
            <div class="scard-head"><h3>Microphone Settings</h3></div>
            <Row label="Microphone" hint="Auto always picks your headset and never a webcam mic. If you choose a specific mic, Clutch switches back to it as soon as it's connected again.">
              <select style="width:320px" value={mic && mic.kind.type === "microphone" ? (mic.kind.device_id ?? "") : ""} onchange={(e) => setMicDevice(val(e))}>
                <option value="">Auto (headset first, never webcam)</option>
                {#each mics as d}<option value={d.id}>{micLabel(d)}</option>{/each}
                {#if mic && mic.kind.type === "microphone" && mic.kind.device_id && !mics.some((d) => mic && mic.kind.type === "microphone" && d.id === mic.kind.device_id)}<option value={mic.kind.device_id}>Saved mic (not connected)</option>{/if}
              </select>
            </Row>
            {#if activeMic}
              <p class="mic-now small"><Icon name="check" size={14} />Recording from <b>{activeMic.name}</b></p>
            {:else}
              <p class="mic-now small warnt"><Icon name="alert" size={14} />No usable microphone right now. Plug in or turn on your headset.</p>
            {/if}
            {#if activeMic?.kind === "webcam"}<p class="mic-now small warnt"><Icon name="alert" size={14} />You picked a webcam microphone. Pick your headset for clearer voice.</p>{/if}
            <Row label="Mic Test" hint="Speak and watch the bars. Adjust the level with the Microphone slider above.">
              <button class="btn" onclick={toggleMic}>{micTesting ? "Stop Test" : "Start Test"}</button>
              {#snippet below()}
                <div class="bars">{#each levels as l}<span style="height:{8 + l * 92}%" class:hot={l > 0.92} class:lit={l > 0.05}></span>{/each}</div>
              {/snippet}
            </Row>
            {#if mic}
              <Row label="Noise Suppression" hint="Removes keyboard clicks, fans and background noise (RNNoise, runs locally).">
                <Toggle checked={mic.noise_suppression} onchange={(v) => patchSource(mic.id, { noise_suppression: v })} />
              </Row>
            {/if}
            <Row label="Push To Talk" hint="Only record your microphone while the hotkey is held. Uses passive raw input, so there's no keyboard hook and no input delay.">
              <Toggle checked={s.audio.push_to_talk} onchange={(v) => save({ audio: { ...s.audio, push_to_talk: v } })} />
              {#snippet below()}
                <div class="row"><span class="muted small" style="flex:1">Push to talk hotkey</span><HotkeyInput value={s.hotkeys.push_to_talk} allowMouse placeholder="Add Hotkey" onchange={(v) => save({ hotkeys: { ...s.hotkeys, push_to_talk: v } })} /></div>
              {/snippet}
            </Row>
          </div>

          <div class="scard">
            <div class="scard-head"><h3>Audio Tracks</h3></div>
            <Row label="Separate audio tracks" hint="Also save Game, Voice chat, Microphone and Other as separate tracks, so you can mute Discord or your mic later in the editor. Players and phones use the mixed track automatically.">
              <Toggle checked={s.audio.separate_tracks} onchange={(v) => save({ audio: { ...s.audio, separate_tracks: v } })} />
            </Row>
            <Row label="Track names">
              <div class="tracks">{#each s.audio.tracks as tr, i}<input value={tr} onchange={(e) => { const t = [...s.audio.tracks]; t[i] = val(e) || tr; save({ audio: { ...s.audio, tracks: t } }); }} />{/each}</div>
            </Row>
            <Row label="Audio quality">
              <select value={s.audio.bitrate_kbps} onchange={(e) => save({ audio: { ...s.audio, bitrate_kbps: Number(val(e)) } })} style="width:160px">{#each [128, 160, 192, 256, 320] as b}<option value={b}>AAC {b} kbps</option>{/each}</select>
            </Row>
          </div>
        {:else if current.id === "screen"}
          <div class="scard">
            <div class="scard-head"><h3>Screen Recording</h3></div>
            <Row label="Monitor Selection" hint="The monitor Clutch records on the desktop. When you're in a recognized game, Clutch picks the game's monitor for you.">
              <select value={s.monitor ?? ""} onchange={(e) => save({ monitor: val(e) || null })} style="width:240px">
                <option value="">Primary monitor</option>
                {#each monitors as m}<option value={m.device}>{m.name}{m.primary ? " (primary)" : ""}</option>{/each}
              </select>
            </Row>
            <Row label="Capture" hint="Game window only keeps notifications and other windows out of your clips.">
              <select value={s.capture_mode} onchange={(e) => save({ capture_mode: val(e) })} style="width:240px">
                <option value="monitor">The game's monitor</option>
                <option value="game_window">Game window only</option>
              </select>
            </Row>
            <Row label="Show Mouse Cursor" hint="Show your mouse cursor in your videos.">
              <Toggle checked={s.video.cursor} onchange={(v) => save({ video: { ...s.video, cursor: v } })} />
            </Row>
          </div>
        {:else if current.id === "games"}
          {#if store.status?.state.game}
            <div class="scard"><Row label="Now playing: {store.status.state.game.name}" hint={store.status.state.game.exe}>
              {#if !s.game_profiles.some((p) => p.exe.toLowerCase() === store.status!.state.game!.exe.toLowerCase())}
                <button class="btn" onclick={() => addProfile(store.status!.state.game!.exe, store.status!.state.game!.name)}><Icon name="plus" />Create profile</button>
              {/if}
            </Row></div>
          {/if}
          {#each s.game_profiles as p (p.exe)}
            <div class="scard">
              <div class="scard-head">
                <Toggle checked={p.enabled} label={false} onchange={(v) => patchProfile(p.exe, { enabled: v })} />
                <input class="pname" value={p.name} onchange={(e) => patchProfile(p.exe, { name: val(e) })} />
                <span class="faint small">{p.exe}</span>
                <div class="spacer"></div>
                <button class="btn ghost icon sm" onclick={() => save({ game_profiles: s.game_profiles.filter((x) => x.exe !== p.exe) })}><Icon name="trash" /></button>
              </div>
              {#if p.enabled}
                <div class="pgrid">
                  <label>Quality<select value={p.preset} onchange={(e) => patchProfile(p.exe, { preset: val(e) })}><option value="">Use global setting</option><option value="competitive">Competitive (1080p60)</option><option value="balanced">Standard (1080p120)</option><option value="high">High (1440p60)</option><option value="max">Maximum</option></select></label>
                  <label>Capture<select value={p.capture_mode ?? ""} onchange={(e) => patchProfile(p.exe, { capture_mode: (val(e) || null) as GameProfile["capture_mode"] })}><option value="">Use global setting</option><option value="monitor">Monitor</option><option value="game_window">Game window</option></select></label>
                  <label>Clip length<select value={p.replay_seconds ?? 0} onchange={(e) => patchProfile(p.exe, { replay_seconds: Number(val(e)) || null })}><option value={0}>Use global setting</option>{#each lengths as l}<option value={l}>{secondsLabel(l)}</option>{/each}</select></label>
                  <label class="chk"><Toggle checked={p.auto_record} label={false} onchange={(v) => patchProfile(p.exe, { auto_record: v })} />Record full sessions</label>
                </div>
              {:else}
                <p class="faint small pad">Clutch ignores this app.</p>
              {/if}
            </div>
          {:else}
            <p class="faint">No game profiles yet. Games are still detected and clipped with your global settings.</p>
          {/each}
          <div class="scard">
            <div class="scard-head"><h3>Add from open windows</h3><div class="spacer"></div><button class="btn sm ghost" onclick={loadWindows}><Icon name="refresh" />Refresh</button></div>
            <div class="win-list">{#each windows as w}<button class="chip" onclick={() => addProfile(w.exe, w.title)} title={w.title}><Icon name="plus" size={12} />{w.exe}</button>{/each}</div>
          </div>
        {:else if current.id === "autoclip"}
          <div class="scard">
            <div class="scard-head"><h3>Auto Clipping</h3></div>
            <Row label="Automatic clipping" hint="Saves highlights automatically using official game integrations: Counter-Strike 2 (3K, 4K, ace) and League of Legends (multikills, aces, steals). VALORANT has no official real-time event API, so it isn't supported. Manual clipping always works.">
              <Toggle checked={s.autoclip.enabled} onchange={(v) => save({ autoclip: { ...s.autoclip, enabled: v } })} />
            </Row>
            {#if s.autoclip.enabled}
              <Row label="Counter-Strike 2" hint="Writes Valve's documented gamestate_integration config into your CS2 cfg folder. Restart CS2 after enabling."><Toggle checked={s.autoclip.cs2} onchange={(v) => save({ autoclip: { ...s.autoclip, cs2: v } })} /></Row>
              <Row label="League of Legends"><Toggle checked={s.autoclip.league} onchange={(v) => save({ autoclip: { ...s.autoclip, league: v } })} /></Row>
              <Row label="Auto-clip length"><input type="number" min="5" max="120" value={s.autoclip.seconds} style="width:80px" onchange={(e) => save({ autoclip: { ...s.autoclip, seconds: Number(val(e)) } })} /><span class="muted small">seconds</span></Row>
            {/if}
          </div>
        {:else if current.id === "uploads"}
          <div class="scard">
            <div class="scard-head"><h3>Share links (optional)</h3></div>
            <p class="muted small doc">Links that play in any browser (Discord, group chats, your phone on mobile data). They're hosted on your own free Clutch share worker. Guide: <code>docs/CLOUD_SHARING.md</code>.</p>
            <Row label="Enable share links"><Toggle checked={s.cloud.enabled} onchange={(v) => save({ cloud: { ...s.cloud, enabled: v } })} /></Row>
            <Row label="Worker URL"><input type="url" placeholder="https://clutch-share.yourname.workers.dev" value={s.cloud.endpoint} style="width:320px" onchange={(e) => save({ cloud: { ...s.cloud, endpoint: val(e).trim() } })} /></Row>
            <Row label="Admin token" hint={s.cloud.has_token ? "A token is saved (encrypted with your Windows account)." : "Stored encrypted with Windows DPAPI; never shown again."}>
              <input type="password" placeholder={s.cloud.has_token ? "••••••••  (saved)" : "Paste token"} bind:value={token} style="width:200px" />
              <button class="btn" onclick={saveToken} disabled={!token}>Save</button>
              <button class="btn" onclick={testCloud} disabled={testing || !s.cloud.endpoint}>{testing ? "Testing…" : "Test"}</button>
            </Row>
            <Row label="Default visibility">
              <select value={s.cloud.default_visibility} onchange={(e) => save({ cloud: { ...s.cloud, default_visibility: val(e) } })} style="width:200px"><option value="unlisted">Anyone with the link</option><option value="public">Public</option><option value="private">Only me</option></select>
            </Row>
            <Row label="Upload while gaming" hint="Off: uploads pause automatically while a game runs, so they never compete with your game for bandwidth.">
              <Toggle checked={s.cloud.upload_while_gaming} onchange={(v) => save({ cloud: { ...s.cloud, upload_while_gaming: v } })} />
            </Row>
            <Row label="Default expiry">
              <select value={s.cloud.default_expiry_days} onchange={(e) => save({ cloud: { ...s.cloud, default_expiry_days: Number(val(e)) } })} style="width:200px"><option value={0}>Never</option><option value={1}>1 day</option><option value={7}>7 days</option><option value={30}>30 days</option></select>
            </Row>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Send to phone</h3></div>
            <Row label="Phone transfer port" hint="Local network port used by Send to Phone. Only clips you share are reachable, with expiring links.">
              <input type="number" min="1024" max="65535" value={s.lan_port} style="width:100px" onchange={(e) => save({ lan_port: Number(val(e)) })} />
            </Row>
          </div>
        {:else if current.id === "storage"}
          <div class="scard">
            <div class="scard-head"><h3>Storage Settings</h3></div>
            <div class="folder-row">
              <label class="grow">Capture Folder Location<div class="row"><input type="text" readonly value={s.clips_dir} /><button class="btn" onclick={() => pickFolder("clips_dir")}>Browse</button><button class="btn icon" title="Open folder" onclick={() => api.post("/api/open-path", { which: "clips" })}><Icon name="external" /></button></div></label>
              <label>Local Storage Limit<select value={limitValue} onchange={(e) => setLimit(val(e))} style="width:150px"><option value="0">No Limit</option>{#each [25, 50, 100, 200, 500, 1000] as g}<option value={String(g)}>{g >= 1000 ? g / 1000 + " TB" : g + " GB"}</option>{/each}{#if s.auto_cleanup && ![25, 50, 100, 200, 500, 1000].includes(s.max_storage_gb)}<option value={String(s.max_storage_gb)}>{s.max_storage_gb} GB</option>{/if}</select></label>
            </div>
            {#if usage?.disk_total}
              <div class="drive">
                <b>Drive {s.clips_dir.slice(0, 3)}</b>
                <div class="muted small">{bytes(usage.disk_free)} of {bytes(usage.disk_total)} available</div>
                <div class="dbar"><div class="c" style="width:{Math.max(0.5, (usage.clips_bytes / usage.disk_total) * 100)}%"></div><div class="o" style="width:{((usage.disk_total - usage.disk_free - usage.clips_bytes) / usage.disk_total) * 100}%"></div></div>
                <div class="legend"><span><i class="c"></i>Clips {bytes(usage.clips_bytes)}</span><span><i class="o"></i>Other {bytes(usage.disk_total - usage.disk_free - usage.clips_bytes)}</span><span><i></i>Available space {bytes(usage.disk_free)}</span></div>
              </div>
            {/if}
            <Row label="Organise by game" hint="Saves clips in a sub-folder per game."><Toggle checked={s.organize_by_game} onchange={(v) => save({ organize_by_game: v })} /></Row>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Storage Management</h3></div>
            <Row label="Automatically Delete Oldest Files" hint="When you're over your storage limit, the oldest non-favorite clips are deleted for you. Deletions cannot be undone.">
              <Toggle checked={s.auto_cleanup} onchange={(v) => save({ auto_cleanup: v })} />
            </Row>
            <Row label="Delete clips older than" hint="0 = never delete by age."><input type="number" min="0" value={s.delete_after_days} style="width:90px" onchange={(e) => save({ delete_after_days: Number(val(e)) })} /><span class="muted small">days</span></Row>
            <Row label="Low disk warning" hint="Clutch warns you, and stops long recordings before the disk fills up."><input type="number" min="1" value={s.low_disk_warning_gb} style="width:90px" onchange={(e) => save({ low_disk_warning_gb: Number(val(e)) })} /><span class="muted small">GB</span></Row>
            <Row label="Run cleanup now" hint="Applies the limits above once, even if automatic cleanup is off.">
              {#if confirmClean}<button class="btn danger" onclick={cleanNow}>Confirm: delete old clips</button>{:else}<button class="btn" onclick={() => (confirmClean = true)}>Clean up…</button>{/if}
            </Row>
          </div>
        {:else if current.id === "sounds"}
          <div class="scard">
            <div class="scard-head"><h3>Sound Alerts</h3></div>
            <Row label="Allow Sounds" hint="Play a short chime when a clip is saved. It's never recorded into your clips.">
              <Toggle checked={s.notify_sound} onchange={(v) => save({ notify_sound: v })} />
            </Row>
          </div>
        {:else if current.id === "notifications"}
          <div class="scard">
            <div class="scard-head"><h3>Notifications & Overlay</h3></div>
            <Row label="In-game toast" hint="A small “Clip saved” card for 2 seconds. Works over borderless/windowed games. Skipped in Competitive mode."><Toggle checked={s.notify_overlay} onchange={(v) => save({ notify_overlay: v })} /></Row>
            <Row label="Windows notification" hint="Also show a Windows notification (Focus Assist may hide it while gaming)."><Toggle checked={s.notify_toast} onchange={(v) => save({ notify_toast: v })} /></Row>
          </div>
        {:else if current.id === "windows"}
          <div class="scard">
            <div class="scard-head"><h3>Application Settings</h3></div>
            <Row label="Automatic Startup" hint="Start Clutch's tiny background recorder when your computer starts. Be ready the moment you start playing."><Toggle checked={s.start_with_windows} onchange={(v) => save({ start_with_windows: v })} /></Row>
            <Row label="Check for updates automatically" hint="Checks once a day. Updates never install while you're playing.">
              <button class="btn" onclick={checkUpdate} disabled={checking}>{checking ? "Checking…" : "Check now"}</button>
              <Toggle checked={s.check_updates} onchange={(v) => save({ check_updates: v })} />
            </Row>
            {#if update?.available || store.status?.update?.available}
              {@const u = update ?? store.status!.update!}
              <div class="update">
                <div class="row"><Icon name="sparkle" /><b>Clutch {u.latest} is available</b><span class="muted">(you have {u.current})</span><div class="spacer"></div><button class="btn primary sm" onclick={installUpdate}>Install & restart</button></div>
                {#if u.notes}<pre class="notes selectable">{u.notes}</pre>{/if}
              </div>
            {/if}
            <Row label="Closing the window" hint="Closing this window never stops recording; Clutch keeps running in the system tray. The window itself uses no memory once closed." />
            <Row label="Exit Clutch completely" hint="Stops the background recorder until you open Clutch again."><button class="btn danger" onclick={() => api.post("/api/quit")}>Exit</button></Row>
          </div>
        {:else if current.id === "performance"}
          <div class="scard">
            <div class="scard-head"><h3>Competitive Performance Mode</h3></div>
            <Row label="Competitive Performance Mode" hint="For ranked play: disables the in-game overlay and UI animations, pauses uploads and auto-clip detection during matches, and defers thumbnails/cleanup until the game closes. Hardware encoding is always used. Clutch never touches the game process or anti-cheat.">
              <Toggle checked={s.competitive_mode} onchange={(v) => save({ competitive_mode: v })} />
            </Row>
          </div>
          <div class="facts">
            <div class="fact"><b>{bytes(store.status?.memory.working_set ?? 0)}</b><span>recorder RAM right now</span></div>
            <div class="fact"><b>{store.status?.recorder?.info.hardware ? "GPU" : store.status?.recorder ? "CPU" : "Idle"}</b><span>{store.status?.recorder?.info.encoder ?? "encoder idle"}</span></div>
            <div class="fact"><b>{store.status?.recorder?.stats.frames_dropped ?? 0}</b><span>dropped frames this session</span></div>
          </div>
          <p class="faint small">Tips for maximum FPS: run the replay buffer only while gaming, keep H264 at 1080p60, and keep the replay buffer on disk. Closing this window frees all UI memory; recording continues in the tray.</p>
        {:else if current.id === "advanced"}
          <div class="scard">
            <div class="scard-head"><h3>Advanced | Recording</h3></div>
            <Row label="Recording Buffer" hint="Where the replay buffer lives while you play. Disk (default) keeps RAM use flat however long your clips are. Memory avoids disk writes but uses about {Math.round(((s.video.bitrate_kbps / 8) * s.replay_seconds) / 1000)} MB at your current settings.">
              {#if !s.replay_in_memory}<button class="btn" onclick={() => pickFolder("buffer_dir")} title={s.buffer_dir ?? "Default (%LOCALAPPDATA%\\Clutch\\buffer)"}><Icon name="folder" />Folder</button>{/if}
              <select value={s.replay_in_memory ? "ram" : "disk"} onchange={(e) => save({ replay_in_memory: val(e) === "ram" })} style="width:150px"><option value="disk">Disk</option><option value="ram">Memory</option></select>
            </Row>
          </div>
          <div class="scard">
            <div class="scard-head"><h3>Troubleshooting</h3></div>
            <Row label="Clutch {store.status?.version}" hint="Open source · GPL-3.0 · No telemetry, no ads, no watermarks.">
              <button class="btn" onclick={() => api.post("/api/open-path", { which: "logs" })}>Logs</button>
              <button class="btn" onclick={() => api.post("/api/open-path", { which: "data" })}>Data folder</button>
            </Row>
          </div>
        {/if}
      </div>
    {/key}
  </div>
</div>

<style>
  .page {
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .side {
    width: 318px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: #101010;
    border-radius: 12px 0 0 0;
    padding: 12px 0 0 12px;
  }
  .search {
    display: block;
    padding-right: 12px;
  }
  .search input {
    height: 40px;
    background: #0a0a0a;
    border-color: #2b2b2b;
    font-size: 14.5px;
  }
  .side-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 8px 12px 16px 0;
  }
  .group {
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--dim);
    padding: 20px 8px 8px;
  }
  .side-scroll button {
    width: 100%;
    display: block;
    height: 36px;
    padding: 0 16px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: #e5e5e5;
    font-size: 15px;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
  }
  .side-scroll button:hover {
    background: #1a1a1a;
  }
  .side-scroll button.on {
    background: #2a2a2a;
    color: #fff;
  }
  .side-foot {
    font-size: 11.5px;
    padding: 12px 8px 16px;
    border-top: 1px solid var(--line);
    margin-right: 12px;
  }
  .content {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
  }
  .inner {
    max-width: 960px;
    margin: 0 auto;
    padding: 30px 32px 60px;
  }
  .hero {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
    margin-bottom: 32px;
  }
  .hero-icon {
    color: #e8e8e8;
    margin-bottom: 4px;
  }
  .hero h1 {
    font-size: 24px;
    font-weight: 700;
  }
  .hero p {
    margin: 0;
    color: var(--text-2);
    max-width: 620px;
  }
  .small {
    font-size: 12.5px;
  }
  .pad {
    padding: 8px 0 12px;
    margin: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .warn {
    display: flex;
    gap: 10px;
    padding: 12px 14px;
    border-radius: 10px;
    background: rgba(245, 158, 11, 0.08);
    border: 1px solid rgba(245, 158, 11, 0.3);
    color: #fde68a;
    margin-bottom: 16px;
    font-size: 13px;
  }
  .warnt {
    color: #fcd34d;
  }
  .plain {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: #fff;
    font-weight: 650;
  }
  .hk-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .hk-ic {
    align-self: flex-start;
    margin-top: 2px;
  }
  .hk-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .hk-text b {
    font-weight: 650;
  }
  .hk-text span {
    color: var(--text-2);
    font-size: 13px;
  }
  .hk-row :global(.hk) {
    width: 220px;
  }
  .len {
    width: 120px;
    height: 40px;
    background-color: #000;
    border-color: transparent;
  }
  .foot-note {
    padding: 12px 0 8px;
    margin: 0;
  }
  .radios {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 14px 0 12px;
  }
  .radio-row {
    display: flex;
    gap: 14px;
    align-items: flex-start;
    padding: 6px 0;
    cursor: pointer;
  }
  .radio-row div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .radio-row b {
    font-weight: 650;
  }
  .radio-row span {
    font-size: 12.5px;
    color: var(--text-2);
  }
  .q-intro {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 14px 0 12px;
  }
  .q-intro span {
    color: var(--text-2);
    font-size: 13px;
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 10px;
  }
  .preset {
    display: flex;
    flex-direction: column;
    gap: 2px;
    align-items: stretch;
    padding: 12px 14px;
    border-radius: 8px;
    border: 1px solid #333;
    background: transparent;
    text-align: left;
    cursor: pointer;
    min-height: 92px;
  }
  .preset b {
    font-size: 14.5px;
  }
  .preset span {
    font-size: 12px;
    color: var(--text-2);
  }
  .preset:hover {
    border-color: #555;
  }
  .preset.on {
    border-color: #fff;
    background: #1f1f1f;
  }
  .preset.on :global(.icon) {
    color: var(--accent);
  }
  .qgrid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 14px 12px;
    padding: 20px 0 14px;
  }
  .qgrid label,
  .pgrid label,
  .folder-row label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  .psst {
    font-size: 13px;
    color: var(--text-2);
    padding: 4px 0 6px;
  }
  .psst b {
    color: #ff6b6b;
  }
  .psst ul {
    margin: 6px 0 0;
    padding-left: 20px;
  }
  .enc {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    padding: 0 0 14px;
  }
  .mixer {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 0 14px;
  }
  .mix-row {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 14px;
    border-radius: 8px;
    background: #1d1d1d;
  }
  .mix-name {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .mix-name b {
    font-weight: 600;
  }
  .mix-name span {
    font-size: 12px;
    color: var(--dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .mix-row .slider {
    width: 220px;
  }
  .mix-row .slider:disabled {
    opacity: 0.35;
  }
  .slider-space {
    width: 270px;
  }
  .pct {
    width: 44px;
    text-align: right;
    font-size: 13px;
  }
  .mix-sub {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px 4px 46px;
  }
  .addlist {
    margin: 6px 0 0 46px;
    padding: 8px;
    border-radius: 10px;
    background: #0f0f0f;
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    max-height: 280px;
    overflow-y: auto;
  }
  .group-s {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: var(--faint);
    font-weight: 700;
    padding: 8px 8px 4px;
  }
  .add-item {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 8px 10px;
    border-radius: 7px;
    border: 0;
    background: transparent;
    cursor: pointer;
    text-align: left;
  }
  .add-item:hover {
    background: var(--raise);
  }
  .add-item .small {
    margin-left: auto;
  }
  .mic-now {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 0 0 4px;
    color: var(--text-2);
  }
  .mic-now :global(.icon) {
    color: var(--accent);
  }
  .mic-now.warnt :global(.icon) {
    color: #fcd34d;
  }
  .bars {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 44px;
  }
  .bars span {
    flex: 1;
    min-width: 3px;
    border-radius: 2px;
    background: #444;
    transition: height 80ms linear;
  }
  .bars span.lit {
    background: #fff;
  }
  .bars span.hot {
    background: #f87171;
  }
  .tracks {
    display: grid;
    grid-template-columns: repeat(4, 110px);
    gap: 6px;
  }
  .doc {
    padding: 12px 0 2px;
    margin: 0;
    line-height: 1.6;
  }
  .pname {
    width: 220px;
    font-weight: 650;
  }
  .pgrid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 12px;
    align-items: end;
    padding: 14px 0;
  }
  .pgrid .chk {
    flex-direction: row;
    align-items: center;
    gap: 8px;
    height: 36px;
  }
  .win-list {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding: 14px 0;
  }
  .folder-row {
    display: flex;
    gap: 20px;
    align-items: flex-end;
    padding: 16px 0;
  }
  .folder-row input[readonly] {
    color: #fff;
  }
  .drive {
    padding: 4px 0 16px;
    border-bottom: 1px solid var(--line);
  }
  .dbar {
    display: flex;
    height: 24px;
    border-radius: 5px;
    background: #0d0d0d;
    overflow: hidden;
    margin: 12px 0 10px;
  }
  .dbar .c {
    background: var(--accent);
  }
  .dbar .o {
    background: #4a4a4a;
  }
  .legend {
    display: flex;
    gap: 18px;
    font-size: 13px;
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .legend i {
    width: 13px;
    height: 13px;
    border-radius: 3px;
    background: #0d0d0d;
    border: 1px solid #333;
  }
  .legend i.c {
    background: var(--accent);
    border: 0;
  }
  .legend i.o {
    background: #4a4a4a;
    border: 0;
  }
  .update {
    padding: 12px 0 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .update :global(.icon) {
    color: var(--accent);
  }
  .notes {
    margin: 0;
    padding: 10px 12px;
    max-height: 180px;
    overflow: auto;
    border-radius: 10px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    font: 12.5px/1.5 var(--font);
    white-space: pre-wrap;
    color: var(--text-2);
  }
  .facts {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
    margin-bottom: 16px;
  }
  .fact {
    padding: 14px 16px;
    border-radius: 12px;
    background: var(--panel);
    display: flex;
    flex-direction: column;
  }
  .fact b {
    font-size: 20px;
    font-family: var(--font-display);
  }
  .fact span {
    font-size: 12px;
    color: var(--dim);
  }
  @media (max-width: 1150px) {
    .presets {
      grid-template-columns: repeat(3, 1fr);
    }
    .qgrid {
      grid-template-columns: repeat(2, 1fr);
    }
    .side {
      width: 250px;
    }
  }
</style>
