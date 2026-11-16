<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, connect, initialPage, type Clip } from "./lib/api";
  import { store, type Page } from "./lib/store.svelte";
  import { duration, bytes } from "./lib/format";
  import Icon from "./components/Icon.svelte";
  import Library from "./pages/Library.svelte";
  import Record from "./pages/Record.svelte";
  import Editor from "./pages/Editor.svelte";
  import Share from "./pages/Share.svelte";
  import Settings from "./pages/Settings.svelte";
  import ClipDetail from "./pages/ClipDetail.svelte";
  import ShareModal from "./pages/ShareModal.svelte";
  import Welcome from "./pages/Welcome.svelte";
  import type { IconName } from "./lib/icons";

  const win = getCurrentWindow();
  let ready = $state(false);
  let showWelcome = $state(false);

  const nav: { id: Page; label: string; icon: IconName }[] = [
    { id: "library", label: "Library", icon: "library" },
    { id: "record", label: "Record", icon: "record" },
    { id: "editor", label: "Editor", icon: "editor" },
    { id: "share", label: "Share", icon: "share" },
    { id: "settings", label: "Settings", icon: "settings" },
  ];

  const st = $derived(store.status);
  const recording = $derived(!!st?.state.recording_kind);
  const pill = $derived.by(() => {
    if (!store.connected || !st) return { cls: "warn", text: "Connecting…" };
    if (st.state.paused) return { cls: "", text: "Paused" };
    if (recording) return { cls: "rec", text: `REC ${duration((st.recorder?.stats.recording_secs ?? 0) * 1000)}` };
    if (st.recorder) return { cls: "live", text: `Replay ${st.replay.seconds}s${st.state.game ? " · " + st.state.game.name : ""}` };
    if (st.state.recorder_error) return { cls: "warn", text: "Recorder error" };
    return { cls: "", text: st.replay.mode === "games_only" ? "Waiting for a game" : "Idle" };
  });

  onMount(async () => {
    try {
      await connect();
      await Promise.all([store.refreshStatus(), store.refreshSettings(), store.refreshJobs()]);
      store.eventLoop();
      store.schedulePoll();
      if (initialPage) await openDeepLink(initialPage);
      else showWelcome = !localStorage.getItem("clutch.welcomed");
    } catch (e) {
      store.fatal = String((e as Error)?.message ?? e);
    }
    ready = true;
    await win.show();
    await win.setFocus();
  });

  /** Deep links: "library", "settings", "editor:<clipId>", "vertical:<clipId>", "clip:<clipId>". */
  async function openDeepLink(link: string) {
    const [page, id] = link.split(":");
    if (id) {
      try {
        const clip = await api.get<Clip>(`/api/clips/${id}`);
        if (page === "clip") store.openClip = clip;
        else store.openEditor(clip, page === "vertical");
        return;
      } catch {
        /* fall through to the page */
      }
    }
    if (nav.some((n) => n.id === page)) store.go(page as Page);
  }

  async function saveReplay() {
    try {
      await api.post("/api/replay/save", {});
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  function onkey(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable) return;
    if (e.ctrlKey && e.key >= "1" && e.key <= "5") {
      store.go(nav[Number(e.key) - 1].id);
      e.preventDefault();
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="shell">
  <div class="titlebar" data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <span class="logo"><Icon name="logo" size={14} /></span>
      <span class="name" data-tauri-drag-region>Clutch</span>
    </div>
    <div class="pill {pill.cls}" data-tauri-drag-region>
      <span class="dot {pill.cls}"></span>
      <span class="tabular">{pill.text}</span>
    </div>
    <div class="spacer" data-tauri-drag-region></div>
    {#if st}
      <span class="mem tabular" title="Memory used by the background recorder (this window is a separate process that exits when closed)">Recorder {bytes(st.memory.working_set)}</span>
    {/if}
    <div class="winctl">
      <button onclick={() => win.minimize()} aria-label="Minimize"><Icon name="minus" size={14} /></button>
      <button onclick={() => win.toggleMaximize()} aria-label="Maximize"><Icon name="square" size={12} /></button>
      <button class="close" onclick={() => win.close()} aria-label="Close" title="Close window (recording keeps running in the tray)"><Icon name="x" size={14} /></button>
    </div>
  </div>

  <div class="body">
    <nav class="sidebar">
      {#each nav as item, i}
        <button class="nav-item" class:active={store.page === item.id} onclick={() => store.go(item.id)} title="{item.label} (Ctrl+{i + 1})">
          <Icon name={item.icon} size={18} />
          <span>{item.label}</span>
          {#if item.id === "share" && store.jobs.some((j) => j.state === "running" || j.state === "paused")}
            <span class="badge-dot"></span>
          {/if}
        </button>
      {/each}
      <div class="spacer"></div>
      <button class="save" onclick={saveReplay} disabled={!st?.recorder} title={st?.recorder ? "Save the last moments now" : "Instant replay is not running"}>
        <Icon name="bolt" size={18} />
        <span class="save-text">
          <strong>Save replay</strong>
          <small>{st?.hotkeys.save_replay || "No hotkey"} · {st?.replay.seconds ?? 30}s</small>
        </span>
      </button>
    </nav>

    <main>
      {#if store.fatal}
        <div class="empty">
          <Icon name="alert" size={32} />
          <h2>Can't reach the Clutch recorder</h2>
          <p class="muted">{store.fatal}</p>
          <button class="btn primary" onclick={() => location.reload()}>Retry</button>
        </div>
      {:else if ready && store.settings}
        {#if store.page === "library"}<Library />
        {:else if store.page === "record"}<Record />
        {:else if store.page === "editor"}<Editor />
        {:else if store.page === "share"}<Share />
        {:else if store.page === "settings"}<Settings />{/if}
      {/if}
    </main>
  </div>
</div>

{#if store.openClip}<ClipDetail />{/if}
{#if store.shareClip}<ShareModal />{/if}
{#if showWelcome && ready && store.settings}<Welcome onclose={() => (showWelcome = false)} />{/if}

<div class="toasts">
  {#each store.toasts as t (t.id)}
    <div class="toast fade-up {t.kind}">
      <Icon name={t.kind === "error" ? "alert" : t.kind === "ok" ? "check" : "info"} size={16} />
      <span>{t.text}</span>
    </div>
  {/each}
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .titlebar {
    height: 42px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 14px;
    padding-left: 14px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .logo {
    width: 24px;
    height: 24px;
    border-radius: 7px;
    background: var(--grad);
    display: grid;
    place-items: center;
    color: white;
    box-shadow: 0 2px 10px rgba(124, 58, 237, 0.35);
  }
  .name {
    font-family: var(--font-display);
    font-weight: 650;
    letter-spacing: -0.01em;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 26px;
    padding: 0 11px;
    border-radius: 999px;
    background: var(--panel);
    border: 1px solid var(--line);
    font-size: 12.5px;
    color: var(--text-2);
  }
  .pill.rec {
    color: #ffb3c0;
    border-color: rgba(255, 59, 92, 0.35);
  }
  .mem {
    font-size: 12px;
    color: var(--faint);
  }
  .winctl {
    display: flex;
    height: 100%;
  }
  .winctl button {
    width: 46px;
    height: 100%;
    border: 0;
    background: transparent;
    color: var(--text-2);
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .winctl button:hover {
    background: var(--raise);
    color: var(--text);
  }
  .winctl .close:hover {
    background: #c42b1c;
    color: white;
  }
  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .sidebar {
    width: 208px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 14px 10px;
    border-right: 1px solid var(--line);
    background: var(--bg);
  }
  .nav-item {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    height: 40px;
    padding: 0 12px;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
    text-align: left;
    transition: background var(--t) var(--ease), color var(--t);
  }
  .nav-item:hover {
    background: var(--panel);
    color: var(--text);
  }
  .nav-item.active {
    background: var(--panel-2);
    color: var(--text);
  }
  .nav-item.active::before {
    content: "";
    position: absolute;
    left: -10px;
    top: 10px;
    bottom: 10px;
    width: 3px;
    border-radius: 0 3px 3px 0;
    background: var(--grad);
  }
  .badge-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent-2);
    margin-left: auto;
  }
  .save {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 12px;
    border-radius: 14px;
    border: 1px solid rgba(139, 92, 246, 0.35);
    background: linear-gradient(135deg, rgba(139, 92, 246, 0.18), rgba(6, 182, 212, 0.1));
    color: white;
    cursor: pointer;
    text-align: left;
    transition: filter var(--t), transform 80ms;
  }
  .save:hover {
    filter: brightness(1.15);
  }
  .save:active {
    transform: translateY(1px);
  }
  .save:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .save-text {
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }
  .save-text small {
    color: var(--text-2);
    font-size: 11.5px;
  }
  main {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    background: radial-gradient(1200px 500px at 85% -10%, rgba(99, 102, 241, 0.06), transparent 60%), var(--bg);
  }
  .toasts {
    position: fixed;
    right: 20px;
    bottom: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 100;
    pointer-events: none;
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: 420px;
    padding: 11px 14px;
    border-radius: 12px;
    background: #1c1c27;
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    font-size: 13.5px;
  }
  .toast.ok :global(.icon) {
    color: var(--ok);
  }
  .toast.error {
    border-color: rgba(239, 68, 68, 0.45);
  }
  .toast.error :global(.icon) {
    color: #ff8080;
  }
</style>
