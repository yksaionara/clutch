<script lang="ts">
  // Live mixer used on the Record page and in Settings → Audio. Changes apply to the running
  // recorder immediately (new audio only; saved clips have their own mixer in the player).
  import { onDestroy } from "svelte";
  import { api, type AudioApp, type AudioMode, type AudioSource } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";
  import type { IconName } from "../lib/icons";

  const s = $derived(store.settings!);
  const mode = $derived<AudioMode>(s.audio.mode ?? "apps");
  const live = $derived(new Map((store.status?.recorder?.stats.audio ?? []).map((a) => [a.id, a])));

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

  interface Strip {
    key: string;
    icon: IconName;
    name: string;
    idle: string;
    src?: AudioSource;
    app?: { exe: string; preset: boolean };
  }
  const exeOf = (x: AudioSource) => (x.kind.type === "app" ? x.kind.exe : "");
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const find = (...types: string[]) => s.audio.sources.find((x) => types.includes(x.kind.type));
  const pcSrc = $derived(find("system", "system_except"));

  const strips = $derived.by(() => {
    const out: Strip[] = [];
    if (mode === "all") out.push({ key: "pc", icon: "volume", name: "PC audio", idle: "Everything your PC plays", src: pcSrc });
    else out.push({ key: "game", icon: "gamepad", name: "Game", idle: store.status?.state.game?.name ?? "Whatever game you're playing", src: find("game") });
    if (mode === "apps" || mode === "custom") {
      const appSources = s.audio.sources.filter((x) => x.kind.type === "app");
      const list = [
        ...PRESET_APPS.map((p) => ({ exe: p.exe, name: p.name, preset: true })),
        ...appSources.filter((a) => !PRESET_APPS.some((p) => same(p.exe, exeOf(a)))).map((a) => ({ exe: exeOf(a), name: a.name, preset: false })),
      ];
      for (const a of list) {
        const exe = a.exe.toLowerCase();
        out.push({ key: exe, icon: exe === "spotify.exe" ? "music" : exe.startsWith("discord") ? "users" : "globe", name: a.name, idle: "Not recorded", src: appSources.find((x) => same(exeOf(x), a.exe)), app: a });
      }
    }
    const mic = find("microphone");
    if (mic) out.push({ key: "mic", icon: "mic", name: "Microphone", idle: "Your voice", src: mic });
    return out;
  });

  function detail(x: Strip): string {
    if (!x.src?.enabled) return x.app ? "Not recorded" : "Off";
    if (x.src.muted) return "Muted";
    const l = live.get(x.src.id);
    if (!l) return x.app ? "Recorded in your clips" : x.idle;
    if (l.state === "active") return x.key === "game" ? x.idle : x.key === "mic" ? l.detail : "Recording";
    return l.detail || l.state;
  }

  // Values being dragged win over what the recorder reports until they are saved.
  let pending = $state<Record<string, number>>({});
  const volume = (src: AudioSource) => pending[src.id] ?? src.volume;
  let timer: number | undefined;

  const copy = (): AudioSource[] => JSON.parse(JSON.stringify(s.audio.sources)).map((x: AudioSource) => ({ ...x, volume: pending[x.id] ?? x.volume }));

  async function saveSources(list: AudioSource[]) {
    clearTimeout(timer);
    timer = undefined;
    const sent = { ...pending };
    await store.saveSettings({ audio: { ...s.audio, sources: list } }, true);
    for (const [id, v] of Object.entries(sent)) if (pending[id] === v) delete pending[id];
  }
  const patch = (id: string, p: Partial<AudioSource>) => saveSources(copy().map((x) => (x.id === id ? { ...x, ...p } : x)));

  function drag(id: string, v: number) {
    // The slider "sticks" at 100% so the original level is easy to find again.
    pending[id] = Math.abs(v - 1) < 0.03 ? 1 : v;
    clearTimeout(timer);
    timer = window.setTimeout(() => saveSources(copy()), 200);
  }
  onDestroy(() => {
    if (timer) saveSources(copy());
  });

  function toggle(x: Strip, on: boolean) {
    if (x.src) return patch(x.src.id, { enabled: on, muted: false });
    if (x.app) add(x.app.exe, x.name);
  }
  function add(exe: string, name: string) {
    adding = false;
    const list = copy();
    const old = list.find((x) => same(exeOf(x), exe));
    if (old) old.enabled = true;
    else list.push({ id: Math.random().toString(36).slice(2, 10), name, kind: { type: "app", exe }, enabled: true, track: PRESET_APPS.find((p) => same(p.exe, exe))?.track ?? 3, volume: 1, muted: false, noise_suppression: false });
    saveSources(list);
  }

  function setExclude(exe: string) {
    saveSources(copy().map((x) => (x.id === pcSrc?.id ? { ...x, kind: exe ? { type: "system_except", exe } : { type: "system" } } : x)));
  }

  let adding = $state(false);
  let apps = $state<AudioApp[]>([]);
  async function toggleAdd() {
    adding = !adding;
    if (adding) apps = await api.get<AudioApp[]>("/api/audio/apps");
  }
  const listed = (exe: string) => strips.some((x) => x.app && same(x.app.exe, exe));
  const level = (peak = 0) => (peak <= 0.001 ? 0 : Math.max(0, Math.min(1, (20 * Math.log10(peak) + 60) / 60)) * 100);
</script>

<div class="mixer">
  {#each strips as x (x.key)}
    {@const on = !!x.src?.enabled}
    {@const v = x.src ? volume(x.src) : 1}
    {@const l = x.src && on ? live.get(x.src.id) : undefined}
    <div class="strip" class:off={!on || x.src?.muted}>
      <input class="check" type="checkbox" checked={on} aria-label="Record {x.name}" title="Record {x.name}" onchange={(e) => toggle(x, e.currentTarget.checked)} />
      <Icon name={x.icon} size={18} />
      <div class="name"><b>{x.name}</b><span title={detail(x)}>{detail(x)}</span></div>
      <div class="fader">
        <input class="slider" type="range" min="0" max="2" step="0.01" value={v} disabled={!on} aria-label="{x.name} volume" title="Double-click for 100%" style="--pct:{(v / 2) * 100}%" oninput={(e) => x.src && drag(x.src.id, Number(e.currentTarget.value))} ondblclick={() => x.src && drag(x.src.id, 1)} />
        <div class="meter"><div style="width:{level(l?.peak)}%" class:hot={(l?.peak ?? 0) > 0.89}></div></div>
      </div>
      <span class="pct tabular">{Math.round(v * 100)}%</span>
      <button class="btn ghost icon sm" class:muted-on={x.src?.muted} disabled={!on} title={x.src?.muted ? "Unmute" : "Mute"} onclick={() => x.src && patch(x.src.id, { muted: !x.src.muted })}><Icon name={x.src?.muted ? "volumeX" : "volume"} /></button>
      {#if x.app && !x.app.preset && x.src}
        <button class="btn ghost icon sm" title="Remove {x.name}" onclick={() => saveSources(copy().filter((y) => y.id !== x.src!.id))}><Icon name="x" /></button>
      {:else}<span class="gap"></span>{/if}
    </div>
  {/each}

  {#if mode === "all"}
    <div class="sub">
      <span class="muted">Leave one app out</span>
      <select value={pcSrc?.kind.type === "system_except" ? pcSrc.kind.exe : ""} onchange={(e) => setExclude(e.currentTarget.value)}>
        <option value="">Nothing (record everything)</option>
        {#each [...PRESET_APPS, ...BROWSERS] as a}<option value={a.exe}>{a.name}</option>{/each}
        {#if pcSrc?.kind.type === "system_except" && ![...PRESET_APPS, ...BROWSERS].some((a) => pcSrc.kind.type === "system_except" && a.exe === pcSrc.kind.exe)}<option value={pcSrc.kind.exe}>{pcSrc.kind.exe}</option>{/if}
      </select>
    </div>
  {:else if mode === "apps"}
    <div class="sub"><button class="btn sm" onclick={toggleAdd}><Icon name="plus" />Add another app</button></div>
    {#if adding}
      <div class="addlist fade-up">
        <div class="group-s">Playing audio now</div>
        {#each apps.filter((a) => !listed(a.exe)) as a}
          <button class="add-item" onclick={() => add(a.exe, a.name)}><span class="dot" class:live={a.active}></span>{a.name}<span class="faint exe">{a.exe}</span></button>
        {:else}
          <div class="faint none">No other apps are playing audio right now.</div>
        {/each}
        <div class="group-s">Browsers</div>
        {#each BROWSERS.filter((b) => !listed(b.exe)) as b}
          <button class="add-item" onclick={() => add(b.exe, b.name)}><Icon name="globe" size={14} />{b.name}</button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .mixer { display: flex; flex-direction: column; gap: 4px; padding: 6px 0 14px; container-type: inline-size; }
  .strip { display: flex; align-items: center; gap: 12px; padding: 11px 12px; border-radius: 8px; background: var(--panel-2); }
  .strip.off > :global(.icon), .strip.off .name, .strip.off .pct { opacity: 0.5; }
  .name { flex: 1 1 110px; min-width: 0; display: flex; flex-direction: column; }
  .name b { font-weight: 600; }
  .name span { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .fader { flex: 1.4 1 120px; min-width: 90px; display: flex; flex-direction: column; gap: 9px; padding-top: 5px; position: relative; }
  .fader::after { content: ""; position: absolute; left: 50%; top: 14px; width: 1px; height: 4px; background: var(--faint); }
  .slider { width: 100%; margin: 0; }
  .slider:disabled { opacity: 0.35; cursor: default; }
  .meter { height: 3px; border-radius: 3px; background: var(--raise-2); overflow: hidden; }
  .meter div { height: 100%; background: var(--ok); transition: width 180ms linear; }
  .meter div.hot { background: var(--danger-text); }
  .pct { width: 42px; text-align: right; font-size: 13px; }
  .gap { width: 30px; flex: none; }
  .muted-on { color: var(--danger-text); }
  .sub { display: flex; align-items: center; gap: 12px; padding: 10px 12px 2px 42px; font-size: 12.5px; }
  .sub select { width: 220px; }
  .addlist { margin: 6px 0 0 42px; padding: 8px; border-radius: 10px; background: var(--bg); border: 1px solid var(--line); display: flex; flex-direction: column; max-height: 280px; overflow-y: auto; }
  .group-s { font-size: 11px; text-transform: uppercase; letter-spacing: 0.07em; color: var(--faint); font-weight: 700; padding: 8px 8px 4px; }
  .add-item { display: flex; align-items: center; gap: 9px; padding: 8px 10px; border-radius: 7px; border: 0; background: transparent; cursor: pointer; text-align: left; }
  .add-item:hover { background: var(--raise); }
  .exe { margin-left: auto; font-size: 12px; }
  .none { padding: 6px 8px 10px; font-size: 12.5px; }
  @container (max-width: 430px) { .gap { display: none; } .strip { gap: 9px; } }
</style>
