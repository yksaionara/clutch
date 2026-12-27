<script lang="ts">
  import { onMount, tick } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, connect, initialPage, type Clip } from "./lib/api";
  import { store, type Page } from "./lib/store.svelte";
  import { fly, scale } from "svelte/transition";
  import { flip } from "svelte/animate";
  import { backOut, cubicOut } from "svelte/easing";
  import { glide, ms } from "./lib/motion";
  import Icon from "./components/Icon.svelte";
  import Dock from "./components/Dock.svelte";
  import ThemePicker from "./components/ThemePicker.svelte";
  import UpdateModal from "./components/UpdateModal.svelte";
  import Library from "./pages/Library.svelte";
  import Record from "./pages/Record.svelte";
  import Editor from "./pages/Editor.svelte";
  import Share from "./pages/Share.svelte";
  import Phone from "./pages/Phone.svelte";
  import Settings from "./pages/Settings.svelte";
  import ClipDetail from "./pages/ClipDetail.svelte";
  import ShareModal from "./pages/ShareModal.svelte";
  import Welcome from "./pages/Welcome.svelte";
  import type { IconName } from "./lib/icons";

  const win = getCurrentWindow();
  let ready = $state(false);
  let showWelcome = $state(false);
  let jobsOpen = $state(false);
  let themeOpen = $state(false);

  const nav: { id: Page; label: string; icon: IconName }[] = [
    { id: "library", label: "Library", icon: "film" },
    { id: "record", label: "Record", icon: "record" },
    { id: "editor", label: "Editor", icon: "scissors" },
    { id: "share", label: "Sharing", icon: "cloudUp" },
    { id: "phone", label: "Phone", icon: "phone" },
    { id: "settings", label: "Settings", icon: "settings" },
  ];

  const st = $derived(store.status);
  const activeJobs = $derived(store.jobs.filter((j) => j.state === "running" || j.state === "paused" || j.state === "queued"));

  onMount(async () => {
    try {
      await connect();
      await Promise.all([store.refreshStatus(), store.refreshSettings(), store.refreshJobs()]);
      store.eventLoop();
      const version = store.status?.version;
      if (version) {
        const before = localStorage.getItem("clutch.version");
        if (before && before !== version) store.toast(`Clutch was updated to ${version}`, "ok");
        localStorage.setItem("clutch.version", version);
      }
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
        if (page === "clip") store.view(clip);
        else store.openEditor(clip, page === "vertical");
        return;
      } catch {
        /* fall through to the page */
      }
    }
    if (nav.some((n) => n.id === page)) store.go(page as Page);
  }

  async function searchLibrary() {
    store.go("library");
    await tick();
    document.querySelector<HTMLInputElement>("#library-search")?.select();
  }

  function onkey(e: KeyboardEvent) {
    if (store.openClip || store.shareClip || store.updateOpen || showWelcome) return;
    if (e.ctrlKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      searchLibrary();
      return;
    }
    if (e.altKey && e.key === "ArrowLeft") return store.back();
    if (e.altKey && e.key === "ArrowRight") return store.forward();
    const t = e.target as HTMLElement;
    if (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable) return;
    if (e.ctrlKey && e.key >= "1" && e.key <= "6") {
      store.go(nav[Number(e.key) - 1].id);
      e.preventDefault();
    }
  }

  function closeMenus(e: MouseEvent) {
    const t = e.target as HTMLElement;
    if (!t.closest(".pop") && !t.closest(".pop-btn")) {
      jobsOpen = themeOpen = false;
    }
  }
</script>

<svelte:window onkeydown={onkey} onmousedown={closeMenus} />

<div class="shell">
  <div class="topbar" data-tauri-drag-region>
    <button class="logo" onclick={() => store.go("library")} aria-label="Library"><Icon name="logo" size={26} /></button>
    <nav class="glide" use:glide={store.page}>
      {#each nav as item, i}
        <button class:on={store.page === item.id} aria-current={store.page === item.id ? "page" : undefined} onclick={() => store.go(item.id)} title="{item.label} (Ctrl+{i + 1})">
          <Icon name={item.icon} size={17} /><span>{item.label}</span>
          {#if item.id === "share" && activeJobs.length}<i class="dot-job"></i>{/if}
        </button>
      {/each}
    </nav>
    <div class="spacer" data-tauri-drag-region></div>

    {#if st?.update?.available}
      <button class="update-pill" transition:scale={{ duration: ms(320), start: 0.7, easing: backOut }} title="Clutch {st.update.latest} installs by itself once you close this window. Click to update now." onclick={() => (store.updateOpen = true)}><Icon name="download" size={15} />Update</button>
    {/if}
    <button class="top-icon" title="Search clips (Ctrl+K)" aria-label="Search clips" onclick={searchLibrary}><Icon name="search" size={18} /></button>
    <div class="anchor">
      <button class="top-icon pop-btn" class:lit={themeOpen} title="Theme" aria-label="Theme" onclick={() => { themeOpen = !themeOpen; jobsOpen = false; }}><Icon name="palette" size={18} /></button>
      {#if themeOpen && store.settings}
        <div class="pop" transition:scale={{ duration: ms(200), start: 0.94, easing: cubicOut }}>
          <div class="pop-head"><b>Theme</b><div class="spacer"></div><button class="link-btn" onclick={() => { themeOpen = false; store.openSettings("appearance"); }}>Make your own</button></div>
          <div class="pop-pad"><ThemePicker small /></div>
        </div>
      {/if}
    </div>
    <div class="anchor">
      <button class="top-icon pop-btn" class:lit={jobsOpen} title="Uploads & exports" aria-label="Uploads and exports" onclick={() => { jobsOpen = !jobsOpen; themeOpen = false; }}>
        <Icon name="bell" size={18} />
        {#if activeJobs.length}<span class="count">{activeJobs.length}</span>{/if}
      </button>
      {#if jobsOpen}
        <div class="pop" transition:scale={{ duration: ms(200), start: 0.94, easing: cubicOut }}>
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
    <div class="winctl">
      <button onclick={() => win.minimize()} aria-label="Minimize"><Icon name="minus" size={14} /></button>
      <button onclick={() => win.toggleMaximize()} aria-label="Maximize"><Icon name="square" size={12} /></button>
      <button class="close" onclick={() => win.close()} aria-label="Close" title="Close window (recording keeps running in the tray)"><Icon name="x" size={14} /></button>
    </div>
  </div>

  {#if st?.state.capture_blocked}
    <div class="blocked" role="alert">
      <Icon name="alert" size={17} />
      <div><b>Clutch can't see {st.state.capture_blocked} in Fullscreen, so its clips show a frozen picture.</b> In the game's video settings, change the display mode to <b>Windowed Fullscreen</b>. To stay in Fullscreen, turn off "Disable fullscreen optimizations" in the Compatibility tab of the game's .exe properties.</div>
    </div>
  {/if}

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
      {:else if store.page === "phone"}<Phone />
      {:else if store.page === "settings"}<Settings />{/if}
    {/if}
  </main>
</div>

{#if ready && st && store.settings && !store.fatal && !store.openClip && !store.selecting && store.page !== "record" && !(store.page === "editor" && store.editorClip)}<Dock />{/if}
{#if store.openClip}<ClipDetail />{/if}
{#if store.shareClip}<ShareModal />{/if}
{#if store.updateOpen && st?.update?.available}<UpdateModal />{/if}
{#if showWelcome && ready && store.settings}<Welcome onclose={() => (showWelcome = false)} />{/if}

<div class="toasts" role="status">
  {#each store.toasts as t (t.id)}
    <div class="toast {t.kind}" animate:flip={{ duration: ms(300) }} in:fly={{ y: 24, duration: ms(420), easing: backOut }} out:fly={{ x: 40, duration: ms(220) }}>
      <Icon name={t.kind === "error" ? "alert" : t.kind === "ok" ? "check" : "info"} size={16} />
      <span>{t.text}</span>
    </div>
  {/each}
</div>

<style>
  .shell { height: 100%; display: flex; flex-direction: column; }
  .topbar { height: var(--topbar); flex: none; display: flex; align-items: center; gap: 4px; padding-left: 16px; }
  .blocked { flex: none; display: flex; gap: 10px; align-items: flex-start; margin: 4px 16px 8px; padding: 11px 14px; border-radius: 12px; border: 1px solid rgba(245, 158, 11, 0.3); background: rgba(245, 158, 11, 0.08); color: var(--warn-text); font-size: 13px; line-height: 1.5; }
  .blocked :global(.icon) { flex: none; margin-top: 1px; }
  .logo { display: grid; place-items: center; width: 38px; height: 38px; margin-right: 10px; border: 0; border-radius: 12px; background: none; color: var(--accent-text); cursor: pointer; transition: transform 700ms var(--spring); }
  :global(.light) .logo { color: var(--ink); }
  .logo:hover { transform: rotate(-40deg); }
  nav { display: flex; gap: 2px; --glide-r: 12px; }
  nav button { position: relative; display: flex; align-items: center; gap: 8px; height: 38px; padding: 0 14px; border: 0; border-radius: 12px; background: none; color: var(--dim); font-weight: 600; cursor: pointer; transition: color var(--t); }
  nav button:hover, nav button.on { color: var(--text); }
  nav button :global(.icon) { transition: transform 420ms var(--spring), color var(--t); }
  nav button:hover :global(.icon) { transform: translateY(-1px) scale(1.1); }
  nav button.on :global(.icon) { color: var(--accent-text); }
  .dot-job { position: absolute; top: 7px; right: 7px; width: 7px; height: 7px; border-radius: 50%; background: var(--accent); }
  .update-pill { display: flex; align-items: center; gap: 6px; flex: none; height: 32px; padding: 0 14px; margin-right: 6px; border: 0; border-radius: 999px; background: var(--accent); color: var(--accent-ink); font-size: 13px; font-weight: 700; cursor: pointer; }
  .top-icon { position: relative; flex: none; width: 38px; height: 38px; display: grid; place-items: center; border: 0; border-radius: 12px; background: none; color: var(--text-2); cursor: pointer; transition: background var(--t), color var(--t), transform 420ms var(--spring); }
  .top-icon:hover, .top-icon.lit { background: var(--raise); color: var(--text); }
  .top-icon:active { transform: scale(0.9); }
  .count { position: absolute; top: 3px; right: 2px; min-width: 17px; height: 17px; padding: 0 4px; border-radius: 9px; background: var(--accent); color: var(--accent-ink); font-size: 10.5px; font-weight: 700; display: grid; place-items: center; }
  .anchor { position: relative; }
  .pop { position: absolute; right: 0; top: 46px; width: 340px; padding: 8px; border-radius: 18px; background: var(--panel); border: 1px solid var(--line-2); box-shadow: var(--shadow); transform-origin: 90% 0; z-index: 60; }
  .pop-head { display: flex; align-items: center; padding: 8px 10px 10px; }
  .pop-pad { padding: 2px 8px 8px; }
  .job { display: flex; gap: 10px; padding: 9px 10px; border-radius: 10px; transition: background var(--t); }
  .job:hover { background: var(--raise); }
  .job-text { flex: 1; min-width: 0; }
  .job-title { font-size: 13px; font-weight: 560; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar { height: 4px; border-radius: 4px; background: var(--raise-2); margin-top: 6px; overflow: hidden; }
  .bar div { height: 100%; border-radius: inherit; background: var(--accent); transition: width 400ms var(--ease); }
  .small { font-size: 12px; }
  .pad { padding: 10px; }
  .winctl { display: flex; height: 100%; margin-left: 8px; }
  .winctl button { width: 46px; height: 100%; border: 0; background: transparent; color: var(--text-2); display: grid; place-items: center; cursor: pointer; transition: background var(--t), color var(--t); }
  .winctl button:hover { background: var(--raise); color: var(--text); }
  .winctl .close:hover { background: #c42b1c; color: white; }
  main { flex: 1; min-height: 0; min-width: 0; overflow: hidden; display: flex; flex-direction: column; background: var(--bg); }
  .toasts { position: fixed; right: 20px; bottom: 24px; display: flex; flex-direction: column; align-items: flex-end; gap: 8px; z-index: 100; pointer-events: none; view-transition-name: toasts; }
  .toast { display: flex; align-items: center; gap: 10px; max-width: 420px; padding: 12px 16px; border-radius: 14px; background: var(--ink); color: var(--bg); box-shadow: var(--shadow); font-size: 13.5px; font-weight: 560; }
  .toast.error { background: var(--danger); color: #fff; }
  @media (max-width: 1060px) { nav button { padding: 0 11px; } nav button:not(.on) span { display: none; } }
</style>
