<script lang="ts">
  import { onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type GameProfile, type UpdateInfo } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, secondsLabel } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import Toggle from "../components/Toggle.svelte";
  import Row from "../components/Row.svelte";
  import Meter from "../components/Meter.svelte";
  import HotkeyInput from "../components/HotkeyInput.svelte";
  import type { IconName } from "../lib/icons";

  const s = $derived(store.settings!);
  const tabs: { id: string; label: string; icon: IconName }[] = [
    { id: "recording", label: "Recording", icon: "record" },
    { id: "audio", label: "Audio", icon: "volume" },
    { id: "hotkeys", label: "Hotkeys", icon: "bolt" },
    { id: "games", label: "Games", icon: "gamepad" },
    { id: "storage", label: "Storage", icon: "folder" },
    { id: "performance", label: "Performance", icon: "gauge" },
    { id: "sharing", label: "Sharing", icon: "share" },
    { id: "general", label: "General", icon: "settings" },
  ];

  const save = (patch: Record<string, unknown>) => store.saveSettings(patch, true);
  const saveVideo = (patch: Record<string, unknown>) => save({ preset: "custom", video: { ...s.video, ...patch } });

  // Encoders
  let encoders = $state<any>(null);
  let detecting = $state(false);
  async function detect() {
    detecting = true;
    encoders = await api.get("/api/encoders");
    detecting = false;
  }

  // Mic test
  let micTesting = $state(false);
  let micLevel = $state(0);
  let micTimer: number | undefined;
  async function toggleMic() {
    micTesting = !micTesting;
    const mic = s.audio.sources.find((x) => x.kind.type === "microphone");
    const device = mic && mic.kind.type === "microphone" ? mic.kind.device_id : null;
    await api.post("/api/audio/mic-test", { on: micTesting, device_id: device });
    clearInterval(micTimer);
    if (micTesting) micTimer = window.setInterval(async () => (micLevel = (await api.get<{ level: number }>("/api/audio/mic-level")).level), 100);
    else micLevel = 0;
  }
  onDestroy(() => {
    clearInterval(micTimer);
    if (micTesting) api.post("/api/audio/mic-test", { on: false });
  });

  // Games
  let windows = $state<{ exe: string; title: string }[]>([]);
  async function loadWindows() {
    const t = await api.get<{ windows: { exe: string; title: string }[] }>("/api/targets");
    windows = t.windows.filter((w, i, a) => w.exe && a.findIndex((x) => x.exe === w.exe) === i);
  }
  function profiles(): GameProfile[] {
    return JSON.parse(JSON.stringify(s.game_profiles));
  }
  function addProfile(exe: string, name: string) {
    if (!exe || s.game_profiles.some((p) => p.exe.toLowerCase() === exe.toLowerCase())) return;
    save({ game_profiles: [...profiles(), { exe, name: name || exe.replace(/\.exe$/i, ""), auto_record: false, preset: "", capture_mode: null, replay_seconds: null, enabled: true }] });
  }
  function patchProfile(exe: string, patch: Partial<GameProfile>) {
    save({ game_profiles: profiles().map((p) => (p.exe === exe ? { ...p, ...patch } : p)) });
  }

  // Storage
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

  // Cloud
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

  // Updates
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
    if (store.settingsTab === "storage") loadUsage();
    if (store.settingsTab === "games") loadWindows();
  });

  const resolutions = [
    ["native", "Native"],
    ["720", "720p"],
    ["1080", "1080p"],
    ["1440", "1440p"],
    ["2160", "2160p (4K)"],
  ];
</script>

<div class="page">
  <nav class="tabs">
    <h1>Settings</h1>
    {#each tabs as t}
      <button class:on={store.settingsTab === t.id} onclick={() => (store.settingsTab = t.id)}><Icon name={t.icon} />{t.label}</button>
    {/each}
  </nav>

  <div class="content">
    {#if store.settingsTab === "recording"}
      <h2>Recording</h2>
      <div class="card section">
        <Row label="Instant replay" hint="Keeps the last moments in a rolling buffer so a hotkey saves what already happened.">
          <Toggle checked={s.replay_enabled} onchange={(v) => save({ replay_enabled: v })} />
        </Row>
        <Row label="When to run the replay buffer" hint="“Only while gaming” has zero recording overhead on the desktop.">
          <select value={s.replay_mode} onchange={(e) => save({ replay_mode: (e.currentTarget as HTMLSelectElement).value })} style="width:210px">
            <option value="always">Always (desktop too)</option>
            <option value="games_only">Only while a game is running</option>
          </select>
        </Row>
        <Row label="Replay length" hint="Custom values from 5 seconds to 60 minutes.">
          <input type="number" min="5" max="3600" value={s.replay_seconds} onchange={(e) => save({ replay_seconds: Number((e.currentTarget as HTMLInputElement).value) })} style="width:90px" />
          <span class="muted">seconds ({secondsLabel(s.replay_seconds)})</span>
        </Row>
        <Row label="Replay buffer location" hint="Disk (default) keeps RAM use low regardless of length. RAM avoids disk writes but uses ~{Math.round((s.video.bitrate_kbps / 8) * s.replay_seconds / 1000)} MB at the current settings.">
          <select value={s.replay_in_memory ? "ram" : "disk"} onchange={(e) => save({ replay_in_memory: (e.currentTarget as HTMLSelectElement).value === "ram" })} style="width:130px">
            <option value="disk">Disk</option>
            <option value="ram">RAM</option>
          </select>
          {#if !s.replay_in_memory}<button class="btn sm" onclick={() => pickFolder("buffer_dir")} title={s.buffer_dir ?? "Default (%LOCALAPPDATA%\\Clutch\\buffer)"}><Icon name="folder" />Folder</button>{/if}
        </Row>
      </div>

      <h3 class="section-title">Quality</h3>
      <div class="card section">
        <Row label="Preset">
          <select value={s.preset} onchange={(e) => save({ preset: (e.currentTarget as HTMLSelectElement).value })} style="width:260px">
            <option value="competitive">Competitive Lightweight — 1080p60</option>
            <option value="balanced">Balanced — 1080p120</option>
            <option value="high">High Quality — 1440p60</option>
            <option value="max">Maximum — native, HEVC</option>
            <option value="custom">Custom</option>
          </select>
        </Row>
        <Row label="Resolution" hint="Never upscales; scaling happens on the GPU.">
          <select value={s.video.resolution} onchange={(e) => saveVideo({ resolution: (e.currentTarget as HTMLSelectElement).value })} style="width:160px">
            {#each resolutions as [v, l]}<option value={v}>{l}</option>{/each}
            {#if !resolutions.some(([v]) => v === s.video.resolution)}<option value={s.video.resolution}>{s.video.resolution}</option>{/if}
          </select>
          <input type="text" placeholder="Custom e.g. 2560x1080" style="width:170px" onchange={(e) => { const v = (e.currentTarget as HTMLInputElement).value.trim(); if (/^\d+x\d+$/i.test(v)) saveVideo({ resolution: v.toLowerCase() }); }} />
        </Row>
        <Row label="Frame rate" hint="Your monitor keeps its full refresh rate (e.g. 360 Hz); this only sets the video frame rate.">
          <select value={s.video.fps} onchange={(e) => saveVideo({ fps: Number((e.currentTarget as HTMLSelectElement).value) })} style="width:160px">
            {#each [30, 60, 120, 144, 240] as f}<option value={f}>{f} fps</option>{/each}
          </select>
        </Row>
        <Row label="Codec" hint="H.264 plays everywhere (Discord, iPhone, browsers). HEVC/AV1 give smaller files at the same quality.">
          <select value={s.video.codec} onchange={(e) => saveVideo({ codec: (e.currentTarget as HTMLSelectElement).value })} style="width:160px">
            <option value="h264">H.264</option>
            <option value="hevc">HEVC (H.265)</option>
            <option value="av1">AV1</option>
          </select>
        </Row>
        <Row label="Bitrate" hint="Higher = sharper fast motion and bigger files.">
          <input type="number" min="1" max="300" value={Math.round(s.video.bitrate_kbps / 1000)} onchange={(e) => saveVideo({ bitrate_kbps: Number((e.currentTarget as HTMLInputElement).value) * 1000 })} style="width:90px" />
          <span class="muted">Mbps</span>
          <select value={s.video.rate_control} onchange={(e) => saveVideo({ rate_control: (e.currentTarget as HTMLSelectElement).value })} style="width:150px">
            <option value="vbr">Variable (VBR)</option>
            <option value="cbr">Constant (CBR)</option>
            <option value="cqp">Constant quality</option>
          </select>
        </Row>
        <Row label="Encoder" hint="Auto picks your GPU's hardware encoder (NVENC on NVIDIA). Software uses the CPU and is only a fallback.">
          <select value={s.video.backend} onchange={(e) => saveVideo({ backend: (e.currentTarget as HTMLSelectElement).value })} style="width:180px">
            <option value="auto">Auto (recommended)</option>
            <option value="nvenc">NVIDIA NVENC</option>
            <option value="amf">AMD AMF</option>
            <option value="qsv">Intel Quick Sync</option>
            <option value="mf">Windows Media Foundation</option>
            <option value="software">Software (CPU)</option>
          </select>
          <select value={s.video.speed} onchange={(e) => saveVideo({ speed: (e.currentTarget as HTMLSelectElement).value })} style="width:150px">
            <option value="fastest">Fastest</option>
            <option value="fast">Fast</option>
            <option value="balanced">Balanced</option>
            <option value="quality">Quality</option>
            <option value="best">Best</option>
          </select>
        </Row>
        <Row label="Capture mouse cursor">
          <Toggle checked={s.video.cursor} onchange={(v) => save({ video: { ...s.video, cursor: v } })} />
        </Row>
        <Row label="Hardware check" hint={encoders?.recommendation ?? "See which encoders work on this PC."}>
          <button class="btn sm" onclick={detect} disabled={detecting}>{detecting ? "Detecting…" : "Detect encoders"}</button>
        </Row>
        {#if encoders?.encoders?.length}
          <div class="enc">
            {#each encoders.encoders as e}<span class="badge ok">{e.name}</span>{/each}
            <span class="faint small">on {encoders.gpu?.name}</span>
          </div>
        {/if}
      </div>

      <h3 class="section-title">Games & capture</h3>
      <div class="card section">
        <Row label="Capture" hint="Game window only keeps notifications and other windows out of your clips.">
          <select value={s.capture_mode} onchange={(e) => save({ capture_mode: (e.currentTarget as HTMLSelectElement).value })} style="width:200px">
            <option value="monitor">The game's monitor</option>
            <option value="game_window">Game window only</option>
          </select>
        </Row>
        <Row label="Detect unknown fullscreen games" hint="Treat any fullscreen app (except browsers, video players, etc.) as a game.">
          <Toggle checked={s.detect_unknown_fullscreen} onchange={(v) => save({ detect_unknown_fullscreen: v })} />
        </Row>
        <Row label="Record full sessions automatically" hint="Records every game session start to finish (crash-safe). Uses more disk space.">
          <Toggle checked={s.auto_record_sessions} onchange={(v) => save({ auto_record_sessions: v })} />
        </Row>
      </div>
    {:else if store.settingsTab === "audio"}
      <h2>Audio</h2>
      <p class="muted lead">Choose which apps end up in your clips on the <button class="link" onclick={() => store.go("record")}>Record page</button>. Excluded apps (like Spotify) still play normally through your headphones.</p>
      <div class="card section">
        <Row label="Separate audio tracks" hint="Saves each track (Game, Voice chat, Microphone, Other) separately as well as the mixed track, so you can rebalance or remove them in the editor. Players and phones use the mixed track automatically.">
          <Toggle checked={s.audio.separate_tracks} onchange={(v) => save({ audio: { ...s.audio, separate_tracks: v } })} />
        </Row>
        <Row label="Track names">
          <div class="tracks">
            {#each s.audio.tracks as tr, i}
              <input value={tr} onchange={(e) => { const t = [...s.audio.tracks]; t[i] = (e.currentTarget as HTMLInputElement).value || tr; save({ audio: { ...s.audio, tracks: t } }); }} />
            {/each}
          </div>
        </Row>
        <Row label="Audio quality">
          <select value={s.audio.bitrate_kbps} onchange={(e) => save({ audio: { ...s.audio, bitrate_kbps: Number((e.currentTarget as HTMLSelectElement).value) } })} style="width:160px">
            {#each [128, 160, 192, 256, 320] as b}<option value={b}>AAC {b} kbps</option>{/each}
          </select>
        </Row>
      </div>
      <h3 class="section-title">Microphone</h3>
      <div class="card section">
        <Row label="Microphone test" hint="Speak and watch the level. Adjust gain with the volume slider on the Record page.">
          <Meter level={micLevel} width={160} />
          <button class="btn sm" onclick={toggleMic}><Icon name="mic" />{micTesting ? "Stop test" : "Test"}</button>
        </Row>
        <Row label="Push-to-talk" hint="Your mic is only recorded while the key is held. Uses passive raw input (no keyboard hook, no input delay).">
          <Toggle checked={s.audio.push_to_talk} onchange={(v) => save({ audio: { ...s.audio, push_to_talk: v } })} />
          <HotkeyInput value={s.hotkeys.push_to_talk} allowMouse onchange={(v) => save({ hotkeys: { ...s.hotkeys, push_to_talk: v } })} />
        </Row>
      </div>
    {:else if store.settingsTab === "hotkeys"}
      <h2>Hotkeys</h2>
      <p class="muted lead">Global hotkeys work in every game. They're registered with Windows directly (no keyboard hooks), so they add zero input latency.</p>
      {#if store.status?.hotkey_errors.length}
        <div class="warn"><Icon name="alert" /><div>{#each store.status.hotkey_errors as e}<div>{e}</div>{/each}</div></div>
      {/if}
      <div class="card section">
        <Row label="Save instant replay" hint="Saves the last {secondsLabel(s.replay_seconds)}."><HotkeyInput value={s.hotkeys.save_replay} onchange={(v) => save({ hotkeys: { ...s.hotkeys, save_replay: v } })} /></Row>
        <Row label="Start / stop recording"><HotkeyInput value={s.hotkeys.toggle_recording} onchange={(v) => save({ hotkeys: { ...s.hotkeys, toggle_recording: v } })} /></Row>
        <Row label="Screenshot"><HotkeyInput value={s.hotkeys.screenshot} onchange={(v) => save({ hotkeys: { ...s.hotkeys, screenshot: v } })} /></Row>
        <Row label="Bookmark moment" hint="Marks a moment in recordings and replays."><HotkeyInput value={s.hotkeys.bookmark} onchange={(v) => save({ hotkeys: { ...s.hotkeys, bookmark: v } })} /></Row>
      </div>
      <h3 class="section-title">Extra replay lengths</h3>
      <div class="card section">
        {#each s.hotkeys.extra_replays as x, i}
          <Row label="Save last {secondsLabel(x.seconds)}">
            <input type="number" min="5" max="3600" value={x.seconds} style="width:90px" onchange={(e) => { const l = [...s.hotkeys.extra_replays]; l[i] = { ...x, seconds: Number((e.currentTarget as HTMLInputElement).value) }; save({ hotkeys: { ...s.hotkeys, extra_replays: l } }); }} />
            <HotkeyInput value={x.key} onchange={(v) => { const l = [...s.hotkeys.extra_replays]; l[i] = { ...x, key: v }; save({ hotkeys: { ...s.hotkeys, extra_replays: l } }); }} />
            <button class="btn ghost icon sm" onclick={() => save({ hotkeys: { ...s.hotkeys, extra_replays: s.hotkeys.extra_replays.filter((_, j) => j !== i) } })}><Icon name="x" /></button>
          </Row>
        {/each}
        <div class="pad-row"><button class="btn sm" onclick={() => save({ hotkeys: { ...s.hotkeys, extra_replays: [...s.hotkeys.extra_replays, { key: "", seconds: 300 }] } })}><Icon name="plus" />Add replay hotkey</button></div>
      </div>
    {:else if store.settingsTab === "games"}
      <h2>Games</h2>
      <p class="muted lead">Clutch recognises popular games automatically. Add a profile to give a game its own quality, auto-recording, or capture mode, or to make Clutch ignore an app.</p>
      {#if store.status?.state.game}
        <div class="card section"><Row label="Now playing: {store.status.state.game.name}" hint={store.status.state.game.exe}>
          {#if !s.game_profiles.some((p) => p.exe.toLowerCase() === store.status!.state.game!.exe.toLowerCase())}
            <button class="btn sm" onclick={() => addProfile(store.status!.state.game!.exe, store.status!.state.game!.name)}><Icon name="plus" />Create profile</button>
          {/if}
        </Row></div>
      {/if}
      <div class="profiles">
        {#each s.game_profiles as p (p.exe)}
          <div class="card profile">
            <div class="row">
              <Toggle checked={p.enabled} onchange={(v) => patchProfile(p.exe, { enabled: v })} />
              <input class="pname" value={p.name} onchange={(e) => patchProfile(p.exe, { name: (e.currentTarget as HTMLInputElement).value })} />
              <span class="faint small">{p.exe}</span>
              <div class="spacer"></div>
              <button class="btn ghost icon sm" onclick={() => save({ game_profiles: s.game_profiles.filter((x) => x.exe !== p.exe) })}><Icon name="trash" /></button>
            </div>
            {#if p.enabled}
              <div class="pgrid">
                <label>Quality<select value={p.preset} onchange={(e) => patchProfile(p.exe, { preset: (e.currentTarget as HTMLSelectElement).value })}>
                  <option value="">Use global setting</option><option value="competitive">Competitive (1080p60)</option><option value="balanced">Balanced (1080p120)</option><option value="high">High (1440p60)</option><option value="max">Maximum</option></select></label>
                <label>Capture<select value={p.capture_mode ?? ""} onchange={(e) => patchProfile(p.exe, { capture_mode: ((e.currentTarget as HTMLSelectElement).value || null) as GameProfile["capture_mode"] })}>
                  <option value="">Use global setting</option><option value="monitor">Monitor</option><option value="game_window">Game window</option></select></label>
                <label>Replay length<select value={p.replay_seconds ?? 0} onchange={(e) => patchProfile(p.exe, { replay_seconds: Number((e.currentTarget as HTMLSelectElement).value) || null })}>
                  <option value={0}>Use global setting</option>{#each [15, 30, 45, 60, 120, 300, 600, 1200] as l}<option value={l}>{secondsLabel(l)}</option>{/each}</select></label>
                <label class="chk"><Toggle checked={p.auto_record} onchange={(v) => patchProfile(p.exe, { auto_record: v })} />Record full sessions</label>
              </div>
            {:else}
              <div class="faint small">Clutch ignores this app.</div>
            {/if}
          </div>
        {:else}
          <div class="faint">No game profiles yet. Games are still detected and clipped with your global settings.</div>
        {/each}
      </div>
      <h3 class="section-title">Add from open windows</h3>
      <div class="win-list">
        {#each windows as w}
          <button class="chip" onclick={() => addProfile(w.exe, w.title)} title={w.title}><Icon name="plus" size={12} />{w.exe}</button>
        {/each}
        <button class="chip" onclick={loadWindows}><Icon name="refresh" size={12} />Refresh</button>
      </div>
    {:else if store.settingsTab === "storage"}
      <h2>Storage</h2>
      <div class="card section">
        <Row label="Clips folder" hint={s.clips_dir}>
          <button class="btn sm" onclick={() => api.post("/api/open-path", { which: "clips" })}><Icon name="external" />Open</button>
          <button class="btn sm" onclick={() => pickFolder("clips_dir")}><Icon name="folder" />Change</button>
        </Row>
        <Row label="Organise by game" hint="Saves clips in a sub-folder per game.">
          <Toggle checked={s.organize_by_game} onchange={(v) => save({ organize_by_game: v })} />
        </Row>
      </div>
      {#if usage}
        <div class="card section usage">
          <div class="row"><b>{bytes(usage.clips_bytes)}</b><span class="muted">in {usage.clip_count} clips</span><div class="spacer"></div>{#if usage.disk_free != null}<span class="muted">{bytes(usage.disk_free)} free of {bytes(usage.disk_total)}</span>{/if}</div>
          {#if usage.disk_total}
            <div class="disk"><div style="width:{(usage.clips_bytes / usage.disk_total) * 100}%" class="mine"></div><div style="width:{((usage.disk_total - usage.disk_free - usage.clips_bytes) / usage.disk_total) * 100}%" class="other"></div></div>
          {/if}
          {#each usage.by_game.slice(0, 8) as g}
            <div class="gbar"><span>{g.game || "Unknown"}</span><div class="track"><div style="width:{usage.clips_bytes ? (g.size / usage.clips_bytes) * 100 : 0}%"></div></div><span class="tabular muted">{bytes(g.size)}</span></div>
          {/each}
          <div class="faint small">Replay buffer: {bytes(usage.buffer_bytes)} (temporary, deleted automatically)</div>
        </div>
      {/if}
      <h3 class="section-title">Automatic cleanup</h3>
      <div class="card section">
        <Row label="Delete old clips automatically" hint="Off by default. Favorites are never deleted. Deleted clips are removed permanently.">
          <Toggle checked={s.auto_cleanup} onchange={(v) => save({ auto_cleanup: v })} />
        </Row>
        <Row label="Keep clips under" hint="Oldest non-favorite clips are removed first when the limit is exceeded.">
          <input type="number" min="1" value={s.max_storage_gb} style="width:90px" onchange={(e) => save({ max_storage_gb: Number((e.currentTarget as HTMLInputElement).value) })} /><span class="muted">GB</span>
        </Row>
        <Row label="Delete clips older than" hint="0 = never delete by age.">
          <input type="number" min="0" value={s.delete_after_days} style="width:90px" onchange={(e) => save({ delete_after_days: Number((e.currentTarget as HTMLInputElement).value) })} /><span class="muted">days</span>
        </Row>
        <Row label="Low disk warning" hint="Clutch warns you, and stops long recordings before the disk fills up.">
          <input type="number" min="1" value={s.low_disk_warning_gb} style="width:90px" onchange={(e) => save({ low_disk_warning_gb: Number((e.currentTarget as HTMLInputElement).value) })} /><span class="muted">GB</span>
        </Row>
        <Row label="Run cleanup now" hint="Applies the limits above once, even if automatic cleanup is off.">
          {#if confirmClean}<button class="btn sm danger" onclick={cleanNow}>Confirm — delete old clips</button>{:else}<button class="btn sm" onclick={() => (confirmClean = true)}>Clean up…</button>{/if}
        </Row>
      </div>
    {:else if store.settingsTab === "performance"}
      <h2>Performance</h2>
      <div class="card section highlight">
        <Row label="Competitive Performance Mode" hint="For ranked play: disables the in-game overlay and UI animations, pauses uploads and auto-clip detection during matches, reduces logging and defers thumbnails/cleanup until the game closes. Hardware encoding is always used. Clutch never touches the game process or anti-cheat.">
          <Toggle checked={s.competitive_mode} onchange={(v) => save({ competitive_mode: v })} />
        </Row>
      </div>
      <div class="facts">
        <div class="fact"><b>{bytes(store.status?.memory.working_set ?? 0)}</b><span>recorder RAM right now</span></div>
        <div class="fact"><b>{store.status?.recorder?.info.hardware ? "GPU" : store.status?.recorder ? "CPU" : "—"}</b><span>{store.status?.recorder?.info.encoder ?? "encoder idle"}</span></div>
        <div class="fact"><b>{store.status?.recorder?.stats.frames_dropped ?? 0}</b><span>dropped frames this session</span></div>
      </div>
      <h3 class="section-title">Notifications</h3>
      <div class="card section">
        <Row label="In-game toast" hint="A small “Clip saved” card for 2 seconds. Works over borderless/windowed games. Skipped in Competitive mode.">
          <Toggle checked={s.notify_overlay} onchange={(v) => save({ notify_overlay: v })} />
        </Row>
        <Row label="Sound" hint="A short chime. It's never recorded into your clips.">
          <Toggle checked={s.notify_sound} onchange={(v) => save({ notify_sound: v })} />
        </Row>
        <Row label="Windows notification" hint="Also show a Windows notification (Focus Assist may hide it while gaming).">
          <Toggle checked={s.notify_toast} onchange={(v) => save({ notify_toast: v })} />
        </Row>
      </div>
      <p class="faint small">Tips for maximum FPS: use “Only while a game is running” for the replay buffer, keep H.264 at 1080p60, and keep the replay buffer on disk (RAM use stays flat). Closing this window frees all UI memory; recording continues in the tray.</p>
    {:else if store.settingsTab === "sharing"}
      <h2>Sharing</h2>
      <div class="card section">
        <Row label="Phone transfer port" hint="Local network port used by Send to Phone. Only clips you share are reachable, with expiring links.">
          <input type="number" min="1024" max="65535" value={s.lan_port} style="width:100px" onchange={(e) => save({ lan_port: Number((e.currentTarget as HTMLInputElement).value) })} />
        </Row>
      </div>
      <h3 class="section-title">Cloud links (optional)</h3>
      <div class="card section">
        <p class="muted small doc">Deploy the open-source Clutch share worker to your free Cloudflare account (R2 storage, free egress), then paste its URL and admin token here. Step-by-step guide: <code>docs/CLOUD_SHARING.md</code> in the repository. Clutch works fully offline without this.</p>
        <Row label="Enable cloud links"><Toggle checked={s.cloud.enabled} onchange={(v) => save({ cloud: { ...s.cloud, enabled: v } })} /></Row>
        <Row label="Worker URL">
          <input type="url" placeholder="https://clutch-share.yourname.workers.dev" value={s.cloud.endpoint} style="width:340px" onchange={(e) => save({ cloud: { ...s.cloud, endpoint: (e.currentTarget as HTMLInputElement).value.trim() } })} />
        </Row>
        <Row label="Admin token" hint={s.cloud.has_token ? "A token is saved (encrypted with your Windows account)." : "Stored encrypted with Windows DPAPI; never shown again."}>
          <input type="password" placeholder={s.cloud.has_token ? "••••••••  (saved)" : "Paste token"} bind:value={token} style="width:220px" />
          <button class="btn sm" onclick={saveToken} disabled={!token}>Save</button>
          <button class="btn sm" onclick={testCloud} disabled={testing || !s.cloud.endpoint}>{testing ? "Testing…" : "Test"}</button>
        </Row>
        <Row label="Default visibility">
          <select value={s.cloud.default_visibility} onchange={(e) => save({ cloud: { ...s.cloud, default_visibility: (e.currentTarget as HTMLSelectElement).value } })} style="width:200px">
            <option value="unlisted">Anyone with the link</option><option value="public">Public</option><option value="private">Only me</option>
          </select>
        </Row>
        <Row label="Default expiry">
          <select value={s.cloud.default_expiry_days} onchange={(e) => save({ cloud: { ...s.cloud, default_expiry_days: Number((e.currentTarget as HTMLSelectElement).value) } })} style="width:200px">
            <option value={0}>Never</option><option value={1}>1 day</option><option value={7}>7 days</option><option value={30}>30 days</option>
          </select>
        </Row>
        <Row label="Upload while gaming" hint="Off: uploads pause automatically while a game runs, so they never compete with your game for bandwidth.">
          <Toggle checked={s.cloud.upload_while_gaming} onchange={(v) => save({ cloud: { ...s.cloud, upload_while_gaming: v } })} />
        </Row>
      </div>
    {:else}
      <h2>General</h2>
      <div class="card section">
        <Row label="Start with Windows" hint="Starts the tiny background recorder at login (no window)."><Toggle checked={s.start_with_windows} onchange={(v) => save({ start_with_windows: v })} /></Row>
        <Row label="Check for updates automatically" hint="Checks GitHub once a day. Updates never install while you're playing.">
          <Toggle checked={s.check_updates} onchange={(v) => save({ check_updates: v })} />
          <button class="btn sm" onclick={checkUpdate} disabled={checking}>{checking ? "Checking…" : "Check now"}</button>
        </Row>
        {#if update?.available || store.status?.update?.available}
          {@const u = update ?? store.status!.update!}
          <div class="update">
            <div class="row"><Icon name="sparkle" /><b>Clutch {u.latest} is available</b><span class="muted">(you have {u.current})</span><div class="spacer"></div><button class="btn primary sm" onclick={installUpdate}>Install & restart</button></div>
            {#if u.notes}<pre class="notes selectable">{u.notes}</pre>{/if}
          </div>
        {/if}
      </div>
      <h3 class="section-title">Optional features</h3>
      <div class="card section">
        <Row label="Automatic clipping" hint="Saves highlights automatically using official game integrations: Counter-Strike 2 (Game State Integration: 3K, 4K, ace) and League of Legends (Live Client API: multikills, aces, steals). VALORANT has no official real-time event API, so it isn't supported. Manual clipping always works.">
          <Toggle checked={s.autoclip.enabled} onchange={(v) => save({ autoclip: { ...s.autoclip, enabled: v } })} />
        </Row>
        {#if s.autoclip.enabled}
          <Row label="Counter-Strike 2" hint="Writes Valve's documented gamestate_integration config into your CS2 cfg folder. Restart CS2 after enabling."><Toggle checked={s.autoclip.cs2} onchange={(v) => save({ autoclip: { ...s.autoclip, cs2: v } })} /></Row>
          <Row label="League of Legends"><Toggle checked={s.autoclip.league} onchange={(v) => save({ autoclip: { ...s.autoclip, league: v } })} /></Row>
          <Row label="Auto-clip length"><input type="number" min="5" max="120" value={s.autoclip.seconds} style="width:80px" onchange={(e) => save({ autoclip: { ...s.autoclip, seconds: Number((e.currentTarget as HTMLInputElement).value) } })} /><span class="muted">seconds</span></Row>
        {/if}
        <Row label="Voice clipping" hint="Say the phrase to save a replay. Uses the offline Windows speech recognizer, and nothing leaves your PC. Off by default; no recognizer runs while off.">
          <input value={s.voice_phrase} style="width:140px" onchange={(e) => save({ voice_phrase: (e.currentTarget as HTMLInputElement).value })} />
          <Toggle checked={s.voice_clip} onchange={(v) => save({ voice_clip: v })} />
        </Row>
      </div>
      <h3 class="section-title">About</h3>
      <div class="card section">
        <Row label="Clutch {store.status?.version}" hint="Open source · GPL-3.0 · No telemetry, no ads, no account, no watermarks.">
          <button class="btn sm" onclick={() => api.post("/api/open-path", { which: "logs" })}>Logs</button>
          <button class="btn sm" onclick={() => api.post("/api/open-path", { which: "data" })}>Data folder</button>
        </Row>
        <Row label="Exit Clutch completely" hint="Stops the background recorder. Closing this window does not stop recording.">
          <button class="btn sm danger" onclick={() => api.post("/api/quit")}>Exit</button>
        </Row>
      </div>
    {/if}
  </div>
</div>

<style>
  .page {
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .tabs {
    width: 210px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 22px 12px;
    border-right: 1px solid var(--line);
  }
  .tabs h1 {
    padding: 0 10px 14px;
  }
  .tabs button {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 36px;
    padding: 0 10px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
    text-align: left;
  }
  .tabs button :global(.icon) {
    width: 16px;
    height: 16px;
  }
  .tabs button:hover {
    color: var(--text);
    background: var(--panel);
  }
  .tabs button.on {
    color: var(--text);
    background: var(--panel-2);
  }
  .content {
    flex: 1;
    overflow-y: auto;
    padding: 22px 32px 40px;
    max-width: 980px;
  }
  .content > h2 {
    font-size: 22px;
    margin-bottom: 16px;
  }
  .section {
    padding: 4px 20px;
    margin-bottom: 22px;
  }
  .section-title {
    margin-top: 6px;
  }
  .lead {
    margin: -6px 0 18px;
    line-height: 1.6;
  }
  .small {
    font-size: 12.5px;
  }
  .doc {
    padding: 12px 0 2px;
    margin: 0;
    line-height: 1.6;
  }
  .link {
    border: 0;
    background: none;
    color: #c4b5fd;
    cursor: pointer;
    padding: 0;
    font: inherit;
    text-decoration: underline;
  }
  .enc {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    padding: 0 0 14px;
  }
  .tracks {
    display: grid;
    grid-template-columns: repeat(4, 110px);
    gap: 6px;
  }
  .warn {
    display: flex;
    gap: 10px;
    padding: 12px 14px;
    border-radius: 12px;
    background: rgba(245, 158, 11, 0.08);
    border: 1px solid rgba(245, 158, 11, 0.3);
    color: #fde68a;
    margin-bottom: 16px;
    font-size: 13px;
  }
  .pad-row {
    padding: 12px 0;
  }
  .profiles {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-bottom: 22px;
  }
  .profile {
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .pname {
    width: 200px;
    font-weight: 600;
  }
  .pgrid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 10px;
    align-items: end;
  }
  .pgrid label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--dim);
    font-weight: 560;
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
  }
  .usage {
    padding: 16px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .disk {
    display: flex;
    height: 10px;
    border-radius: 10px;
    background: var(--bg-2);
    overflow: hidden;
  }
  .disk .mine {
    background: var(--grad);
  }
  .disk .other {
    background: #33334a;
  }
  .gbar {
    display: grid;
    grid-template-columns: 160px 1fr 80px;
    gap: 12px;
    align-items: center;
    font-size: 12.5px;
  }
  .gbar span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gbar .track {
    height: 6px;
    border-radius: 6px;
    background: var(--bg-2);
    overflow: hidden;
  }
  .gbar .track div {
    height: 100%;
    background: var(--accent);
  }
  .gbar span:last-child {
    text-align: right;
  }
  .highlight {
    background: linear-gradient(135deg, rgba(139, 92, 246, 0.1), transparent 60%), var(--panel);
    border-color: rgba(139, 92, 246, 0.35);
  }
  .facts {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
    margin-bottom: 22px;
  }
  .fact {
    padding: 14px 16px;
    border-radius: 14px;
    background: var(--panel);
    border: 1px solid var(--line);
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
  .update {
    padding: 12px 0 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .update :global(.icon) {
    color: #c4b5fd;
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
</style>
