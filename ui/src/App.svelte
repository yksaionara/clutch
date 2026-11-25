<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, connect, initialPage, type Clip } from "./lib/api";
  import { store, type Page } from "./lib/store.svelte";
  import { duration, secondsLabel } from "./lib/format";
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
  let jobsOpen = $state(false);

  const nav: { id: Page; label: string; icon: IconName }[] = [
    { id: "library", label: "Library", icon: "film" },
    { id: "record", label: "Record", icon: "record" },
    { id: "editor", label: "Editor", icon: "scissors" },
    { id: "share", label: "Uploads & sharing", icon: "cloudUp" },
  ];

  const st = $derived(store.status);
  const recording = $derived(!!st?.state.recording_kind);
  const status = $derived.by(() => {
    if (!store.connected || !st) return { cls: "warn", text: "Connecting…" };
    if (st.state.paused) return { cls: "", text: "Capture paused" };
    if (recording) return { cls: "rec", text: `Recording ${duration((st.recorder?.stats.recording_secs ?? 0) * 1000)}` };
    if (st.state.game) return { cls: "live", text: st.state.game.name };
    if (st.recorder) return { cls: "live", text: "Recording desktop" };
    if (st.state.recorder_error) return { cls: "warn", text: "Recorder error" };
    return { cls: "", text: "Waiting For Game" };
  });
  const activeJobs = $derived(store.jobs.filter((j) => j.state === "running" || j.state === "paused" || j.state === "queued"));
  const shortLen = (s: number) => (s < 60 ? `${s}s` : s % 60 === 0 ? `${s / 60}m` : secondsLabel(s));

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

  /** Deep links: "library", "settings[:tab]", "editor:<clipId>", "vertical:<clipId>", "clip:<clipId>". */
  async function openDeepLink(link: string) {
    const [page, id] = link.split(":");
    if (page === "settings" && id) return store.openSettings(id);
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
    if (nav.some((n) => n.id === page) || page === "settings") store.go(page as Page);
  }

  async function call(path: string, body = {}) {
    try {
      await api.post(path, body);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  function onkey(e: KeyboardEvent) {
    if (e.altKey && e.key === "ArrowLeft") return store.back();
    if (e.altKey && e.key === "ArrowRight") return store.forward();
    const t = e.target as HTMLElement;
    if (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable) return;
    if (e.ctrlKey && e.key >= "1" && e.key <= "5") {
      store.go(nav[Number(e.key) - 1].id);
      e.preventDefault();
    }
  }

  function closeMenus(e: MouseEvent) {
    const t = e.target as HTMLElement;
    if (!t.closest(".pop") && !t.closest(".pop-btn")) {
      jobsOpen = false;
    }
  }
</script>

<svelte:window onkeydown={onkey} onmousedown={closeMenus} />

<div class="shell">
  <div class="titlebar" data-tauri-drag-region>
    <button class="logo" onclick={() => store.go("library")} aria-label="Library"><Icon name="logo" size={20} /></button>
    <button class="nav-arrow" onclick={() => store.back()} disabled={!store.history.length} aria-label="Back"><Icon name="arrowLeft" size={16} /></button>
    <button class="nav-arrow" onclick={() => store.forward()} disabled={!store.future.length} aria-label="Forward"><Icon name="arrowRight" size={16} /></button>

    <div class="chips" data-tauri-drag-region>
      <span class="chip-s {status.cls}" title={st?.state.recorder_error ?? ""}>
        <Icon name="gamepad" size={16} />
        <span class="tabular">{status.text}</span>
      </span>
      {#if st}
        <button class="chip-s btn-like" onclick={() => call("/api/replay/save")} disabled={!st.recorder} title={st.recorder ? "Save a clip now" : "The replay buffer starts when a game is running"}>
          {#if st.hotkeys.save_replay}<kbd>{st.hotkeys.save_replay}</kbd>{/if}Clip {shortLen(st.replay.seconds)}
        </button>
        <button class="chip-s btn-like" class:rec={recording} onclick={() => call("/api/recording/toggle")} title="Start or stop a long recording">
          {#if st.hotkeys.toggle_recording}{#each st.hotkeys.toggle_recording.split("+") as k}<kbd>{k}</kbd>{/each}{/if}{recording ? "Stop Recording" : "Long Recording"}
        </button>
        <button class="chip-s btn-like" onclick={() => store.openSettings("autoclip")}>Auto Clip <b class:on={st.autoclip}>{st.autoclip ? "ON" : "OFF"}</b></button>
      {/if}
    </div>

    <div class="spacer" data-tauri-drag-region></div>

    <button class="top-icon" title="Search your clips" onclick={() => store.go("library")}><Icon name="search" size={20} /></button>
    <div class="anchor">
      <button class="top-icon pop-btn" title="Uploads & exports" onclick={() => (jobsOpen = !jobsOpen)}>
        <Icon name="bell" size={20} />
        {#if activeJobs.length}<span class="count">{activeJobs.length}</span>{/if}
      </button>
      {#if jobsOpen}
        <div class="pop fade-up">
          <div class="pop-head"><b>Activity</b><div class="spacer"></div><button class="link-btn" onclick={() => ((jobsOpen = false), store.go("share"))}>See all</button></div>
          {#each store.jobs.slice(0, 6) as j (j.id)}
            <div class="job">
              <Icon name={j.kind === "upload" ? "cloudUp" : "film"} size={16} />
              <div class="job-text">
                <div class="job-title">{j.kind === "upload" ? "Uploading" : "Exporting"} · {j.title}</div>
                <div class="faint small">{j.state === "done" ? "Done" : j.state === "failed" ? j.message : j.message || j.state}</div>
                {#if j.state === "running" || j.state === "paused"}<div class="bar"><div style="width:{j.progress * 100}%"></div></div>{/if}
              </div>
            </div>
          {:else}
            <div class="faint small pad">Nothing yet. Uploads and exports show up here.</div>
          {/each}
        </div>
      {/if}
    </div>
    <div class="divider"></div>
    <div class="winctl">
      <button onclick={() => win.minimize()} aria-label="Minimize"><Icon name="minus" size={14} /></button>
      <button onclick={() => win.toggleMaximize()} aria-label="Maximize"><Icon name="square" size={12} /></button>
      <button class="close" onclick={() => win.close()} aria-label="Close" title="Close window (recording keeps running in the tray)"><Icon name="x" size={14} /></button>
    </div>
  </div>

  <div class="body">
    <nav class="rail">
      {#each nav as item, i}
        <button class="rail-item" class:active={store.page === item.id} onclick={() => store.go(item.id)} title="{item.label} (Ctrl+{i + 1})">
          <Icon name={item.icon} size={22} />
          {#if item.id === "share" && activeJobs.length}<span class="badge-dot"></span>{/if}
        </button>
      {/each}
      <div class="spacer"></div>
      <button class="rail-item" class:active={store.page === "settings"} onclick={() => store.go("settings")} title="Settings"><Icon name="settings" size={22} /></button>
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
    height: 46px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding-left: 12px;
    background: var(--bg);
  }
  .logo {
    width: 40px;
    height: 34px;
    display: grid;
    place-items: center;
    border: 0;
    background: transparent;
    color: #fff;
    cursor: pointer;
    margin-right: 6px;
  }
  .nav-arrow {
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .nav-arrow:hover:not(:disabled) {
    background: var(--raise);
    color: #fff;
  }
  .nav-arrow:disabled {
    color: #444;
    cursor: default;
  }
  .chips {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: 12px;
    min-width: 0;
    overflow: hidden;
  }
  .chip-s {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 30px;
    padding: 0 9px;
    border-radius: 8px;
    border: 0;
    background: transparent;
    color: var(--text-2);
    font-size: 13.5px;
    font-weight: 560;
    white-space: nowrap;
  }
  .chip-s.live {
    color: #fff;
  }
  .chip-s.live :global(.icon) {
    color: var(--accent);
  }
  .chip-s.rec,
  .chip-s.rec :global(.icon) {
    color: #ff8aa0;
  }
  .chip-s.warn :global(.icon) {
    color: var(--warn);
  }
  .btn-like {
    cursor: pointer;
  }
  .btn-like:hover:not(:disabled) {
    background: var(--raise);
    color: #fff;
  }
  .btn-like:disabled {
    cursor: default;
  }
  .chip-s kbd {
    background: #262626;
    border: 0;
    color: #fff;
    font-size: 11px;
    padding: 3px 6px;
    margin-right: -2px;
  }
  .chip-s b {
    font-weight: 600;
  }
  .chip-s b.on {
    color: var(--accent);
  }
  .top-icon {
    position: relative;
    width: 38px;
    height: 38px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: #fff;
    cursor: pointer;
  }
  .top-icon:hover {
    background: var(--raise);
  }
  .count {
    position: absolute;
    top: 3px;
    right: 2px;
    min-width: 17px;
    height: 17px;
    padding: 0 4px;
    border-radius: 9px;
    background: #ef4444;
    color: #fff;
    font-size: 10.5px;
    font-weight: 700;
    display: grid;
    place-items: center;
  }
  .anchor {
    position: relative;
  }
  .pop {
    position: absolute;
    right: 0;
    top: 44px;
    width: 330px;
    padding: 8px;
    border-radius: 12px;
    background: #1a1a1a;
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    z-index: 60;
  }
  .pop-head {
    display: flex;
    align-items: center;
    padding: 6px 8px 10px;
  }
  .job {
    display: flex;
    gap: 10px;
    padding: 8px;
    border-radius: 8px;
  }
  .job:hover {
    background: var(--raise);
  }
  .job-text {
    flex: 1;
    min-width: 0;
  }
  .job-title {
    font-size: 13px;
    font-weight: 560;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .bar {
    height: 4px;
    border-radius: 4px;
    background: #333;
    margin-top: 6px;
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--accent);
  }
  .small {
    font-size: 12px;
  }
  .pad {
    padding: 10px 8px;
  }
  .divider {
    width: 1px;
    height: 22px;
    background: var(--line-2);
    margin: 0 4px 0 10px;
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
  .rail {
    width: 66px;
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 10px 0 14px;
    background: var(--bg);
  }
  .rail-item {
    position: relative;
    width: 44px;
    height: 44px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: #d6d6d6;
    cursor: pointer;
    transition: background var(--t), color var(--t);
  }
  .rail-item:hover {
    background: #1c1c1c;
    color: #fff;
  }
  .rail-item.active {
    background: #262626;
    color: #fff;
  }
  .badge-dot {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
  }
  main {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    background: var(--bg);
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
    border-radius: 10px;
    background: #1c1c1c;
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    font-size: 13.5px;
  }
  .toast.ok :global(.icon) {
    color: var(--accent);
  }
  .toast.error {
    border-color: rgba(239, 68, 68, 0.45);
  }
  .toast.error :global(.icon) {
    color: #ff8080;
  }
</style>
