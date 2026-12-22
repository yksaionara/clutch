<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api, thumbUrl, mediaUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { duration, bytes, kindLabel } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import type { IconName } from "../lib/icons";

  import { layout, visibleRows, GAP } from "../lib/grid";

  let all = $state.raw<Clip[]>([]);
  let period = $state(0);
  let location = $state("");
  let compact = $state(localStorage.getItem("library.compact") === "true");
  let previews = $state(localStorage.getItem("library.previews") !== "false");
  let scroll = $state(0);
  let width = $state(0);
  let height = $state(0);
  let scroller: HTMLDivElement;
  let busy = $state(false);
  let view = $state("all");
  let game = $state("");
  let sort = $state("newest");
  let q = $state(store.librarySearch);
  let loading = $state(true);
  let hoverId = $state<string | null>(null);
  let dragging = $state(false);
  let selecting = $state(false);
  let selected = $state<string[]>([]);
  let confirmBulk = $state(false);
  let usage = $state<{ clips_bytes: number; disk_total: number; disk_free: number } | null>(null);
  let hoverTimer: number | undefined;
  let unlisten: (() => void) | undefined;

  const views: { id: string; label: string; icon: IconName; match: (c: Clip) => boolean }[] = [
    { id: "all", label: "All media", icon: "library", match: () => true },
    { id: "clips", label: "Clips", icon: "scissors", match: (c) => c.kind === "replay" },
    { id: "recordings", label: "Recordings", icon: "record", match: (c) => c.kind === "session" || c.kind === "manual" },
    { id: "screenshots", label: "Screenshots", icon: "camera", match: (c) => c.kind === "screenshot" },
    { id: "exports", label: "Exports", icon: "film", match: (c) => c.kind === "export" },
    { id: "imported", label: "Imported", icon: "import", match: (c) => c.kind === "import" },
  ];
  const collections: { id: string; label: string; icon: IconName; match: (c: Clip) => boolean }[] = [
    { id: "favorites", label: "Favorites", icon: "star", match: (c) => c.favorite },
    { id: "marked", label: "Bookmarked", icon: "bookmark", match: c => c.bookmarks.length > 0 },
    { id: "links", label: "Shared links", icon: "link", match: (c) => !!c.share_url },
  ];
  const matcher = (id: string) => [...views, ...collections].find((v) => v.id === id)?.match ?? (() => true);

  let request: AbortController | undefined;
  async function load() {
    request?.abort();
    const controller = request = new AbortController();
    const { signal } = controller;
    try {
      const [clips, u] = await Promise.all([
        api.get<Clip[]>(`/api/clips?sort=${sort}&limit=5000`, signal),
        api.get<typeof usage>("/api/storage", signal).catch(() => null),
      ]);
      if (signal.aborted) return;
      all = clips;
      usage = u;
    } catch (e) {
      if (!signal.aborted) store.toast(String((e as Error).message), "error");
    }
    if (!signal.aborted) loading = false;
  }

  $effect(() => {
    void [sort, store.libraryTick];
    if (busy) return;
    const timer = setTimeout(load, 100);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    void [sort, view, game, q, period, location, compact];
    scroller?.scrollTo(0, 0);
    endHover();
    endSelect();
  });

  $effect(() => {
    localStorage.setItem("library.compact", String(compact));
    localStorage.setItem("library.previews", String(previews));
    if (!previews || store.openClip || store.shareClip || store.status?.competitive_mode || selecting) endHover();
  });

  const games = $derived.by(() => {
    const m = new Map<string, number>();
    for (const c of all) if (c.game) m.set(c.game, (m.get(c.game) ?? 0) + 1);
    return [...m.entries()].sort((a, b) => b[1] - a[1]);
  });

  const filtered = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    const m = matcher(view);
    const since = period ? Date.now() - period * 86400000 : 0;
    return all.filter(
      (c) =>
        m(c) && c.created_at >= since &&
        (!location || c.exists === (location === "local")) &&
        (!game || c.game === game) &&
        (!needle || c.title.toLowerCase().includes(needle) || c.description.toLowerCase().includes(needle) || c.game.toLowerCase().includes(needle) || c.tags.some((t) => t.toLowerCase().includes(needle))),
    );
  });

  const groups = $derived.by(() => {
    if (sort !== "newest" && sort !== "oldest") return [{ label: "", clips: filtered }];
    const out: { label: string; clips: Clip[] }[] = [];
    const today = new Date();
    const yesterday = new Date();
    yesterday.setDate(today.getDate() - 1);
    const thisYear = new Intl.DateTimeFormat(undefined, { month: "long", day: "numeric" });
    const older = new Intl.DateTimeFormat(undefined, { month: "long", day: "numeric", year: "numeric" });
    let last = "";
    for (const c of filtered) {
      const d = new Date(c.created_at);
      const key = d.toDateString();
      if (key !== last) {
        const label = key === today.toDateString() ? "Today" : key === yesterday.toDateString() ? "Yesterday" : (d.getFullYear() === today.getFullYear() ? thisYear : older).format(d);
        out.push({ label, clips: [] });
        last = key;
      }
      out[out.length - 1].clips.push(c);
    }
    return out;
  });

  const grid = $derived(layout(groups, width, compact));
  const rows = $derived(visibleRows(grid.rows, scroll, height, grid.rowHeight));
  const selection = $derived(new Set(selected));
  const canCombine = $derived(selected.length >= 2 && all.filter(c => selection.has(c.id) && c.exists && c.kind !== "screenshot").length === selected.length);
  const constrained = $derived(!!(q || game || period || location || view !== "all"));

  $effect(() => { store.libraryResults = filtered; });

  function reset() {
    view = "all";
    game = q = location = "";
    period = 0;
  }

  async function toggleFav(c: Clip, e: MouseEvent) {
    e.stopPropagation();
    const favorite = !c.favorite;
    try {
      await api.patch(`/api/clips/${c.id}`, { favorite });
      all = all.map(item => item.id === c.id ? { ...item, favorite } : item);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  async function importFiles(paths?: string[]) {
    const files = paths ?? ((await open({ multiple: true, title: "Import videos", filters: [{ name: "Videos", extensions: ["mp4", "mov", "m4v", "mkv", "webm"] }] })) as string[] | null);
    if (!files || files.length === 0) return;
    const r = await api.post<{ added: string[]; errors: string[] }>("/api/import", { paths: files });
    store.toast(`Imported ${r.added.length} video${r.added.length === 1 ? "" : "s"}${r.errors.length ? ` · ${r.errors.length} skipped` : ""}`, r.errors.length && !r.added.length ? "error" : "ok");
    load();
  }

  function clickClip(c: Clip) {
    if (busy) return;
    if (!selecting) {
      store.openClip = c;
      return;
    }
    confirmBulk = false;
    selected = selection.has(c.id) ? selected.filter((x) => x !== c.id) : [...selected, c.id];
  }

  function endSelect() {
    selecting = false;
    selected = [];
    confirmBulk = false;
  }

  async function combine() {
    const ids = all.filter((c) => selection.has(c.id)).sort((a, b) => a.created_at - b.created_at).map((c) => c.id);
    try {
      await api.post("/api/combine", { clip_ids: ids, output: { codec: "h264", quality: "high" } });
      store.toast(`Combining ${ids.length} clips. Progress is under Uploads & sharing.`, "ok");
      await store.refreshJobs();
      endSelect();
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  async function bulkDelete() {
    if (busy) return;
    busy = true;
    let n = 0;
    const ids = selected;
    for (const id of ids) {
      try {
        await api.del(`/api/clips/${id}`);
        n++;
      } catch {}
    }
    store.toast(`Moved ${n} item${n === 1 ? "" : "s"} to the Recycle Bin${n < ids.length ? " · " + (ids.length - n) + " failed" : ""}`, n < ids.length ? "error" : "ok");
    busy = false;
    endSelect();
  }

  async function copyLink(c: Clip, e: MouseEvent) {
    e.stopPropagation();
    await api.post("/api/clipboard", { text: c.share_url });
    store.toast("Link copied", "ok");
  }

  function startHover(id: string) {
    clearTimeout(hoverTimer);
    if (!previews || store.status?.competitive_mode || selecting || document.hidden || store.openClip || store.shareClip) return;
    hoverTimer = window.setTimeout(() => (hoverId = id), 450);
  }
  function endHover() {
    clearTimeout(hoverTimer);
    hoverId = null;
  }

  onMount(() => {
    let disposed = false;
    void getCurrentWebview().onDragDropEvent((ev) => {
      if (store.page !== "library") return;
      if (ev.payload.type === "over" || ev.payload.type === "enter") dragging = true;
      else if (ev.payload.type === "leave") dragging = false;
      else if (ev.payload.type === "drop") {
        dragging = false;
        importFiles(ev.payload.paths);
      }
    }).then(stop => { if (disposed) stop(); else unlisten = stop; });
    return () => { disposed = true; };
  });
  onDestroy(() => {
    unlisten?.();
    request?.abort();
    endHover();
    store.libraryResults = [];
    store.librarySearch = q;
  });

  const day = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
  const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
</script>

<svelte:document onvisibilitychange={endHover} />
<svelte:window onblur={endHover} />

<div class="page">
  <aside class="side">
    <div class="side-title"><h1>Library</h1></div>
    <div class="side-scroll">
      {#each views as v}
        {@const n = all.filter(v.match).length}
        {#if v.id === "all" || v.id === "clips" || n}
          <button class="item" class:on={view === v.id} onclick={() => (view = v.id)}><Icon name={v.icon} /><span>{v.label}</span><em>{n}</em></button>
        {/if}
      {/each}
      <div class="group">Collections</div>
      {#each collections as v}
        <button class="item" class:on={view === v.id} onclick={() => (view = v.id)}><Icon name={v.icon} /><span>{v.label}</span><em>{all.filter(v.match).length || ""}</em></button>
      {/each}
      {#if games.length}
        <div class="group">Games</div>
        {#each games as [g, n]}
          <button class="item" class:on={game === g} onclick={() => (game = game === g ? "" : g)}><Icon name="gamepad" /><span>{g}</span><em>{n}</em></button>
        {/each}
      {/if}
    </div>
    <button class="item import" onclick={() => importFiles()}><Icon name="import" /><span>Import videos</span></button>
    {#if usage?.disk_total}
      <div class="storage">
        <div class="row"><span class="group" style="padding:0">PC storage</span><div class="spacer"></div><button class="btn ghost icon sm" onclick={() => store.openSettings("storage")} title="Storage settings"><Icon name="settings" size={14} /></button></div>
        <div class="sbar"><div style="width:{Math.max(1, ((usage.disk_total - usage.disk_free) / usage.disk_total) * 100)}%"></div></div>
        <div class="faint small">{bytes(usage.clips_bytes)} of clips · {bytes(usage.disk_free)} free</div>
      </div>
    {/if}
  </aside>

  <section class="content">
    <div class="toolbar">
      <b class="lbl">Filters</b>
      <select bind:value={game} title="Game" class:set={!!game}>
        <option value="">Game</option>
        {#each games as [g]}<option value={g}>{g}</option>{/each}
      </select>
      <select bind:value={period} title="Date captured" class:set={!!period}>
        <option value={0}>Date</option>
        <option value={1}>Last 24 hours</option>
        <option value={7}>Last 7 days</option>
        <option value={30}>Last 30 days</option>
        <option value={90}>Last 90 days</option>
      </select>
      <select bind:value={location} title="File location" class:set={!!location}>
        <option value="">Location</option>
        <option value="local">On this PC</option>
        <option value="missing">Missing</option>
      </select>
      {#if constrained}<button class="tool" title="Clear filters" onclick={reset}><Icon name="x" /></button>{/if}
      <div class="spacer"></div>
      <span class="total">{filtered.length.toLocaleString()} item{filtered.length === 1 ? "" : "s"}{all.length === 5000 ? " (newest 5,000)" : ""}</span>
      <select bind:value={sort} title="Sort">
        <option value="newest">Newest</option>
        <option value="oldest">Oldest</option>
        <option value="longest">Longest</option>
        <option value="largest">Largest</option>
        <option value="title">Title A–Z</option>
      </select>
      <button class="tool" class:lit={selecting} title={selecting ? "Stop selecting" : "Select several"} onclick={() => (selecting ? endSelect() : (selecting = true))}><Icon name="check" size={17} /></button>
      <button class="tool" class:lit={compact} aria-pressed={compact} title="Smaller cards" onclick={() => (compact = !compact)}><Icon name="library" size={17} /></button>
      <button class="tool" disabled={store.status?.competitive_mode} class:lit={previews && !store.status?.competitive_mode} aria-pressed={previews && !store.status?.competitive_mode} title={store.status?.competitive_mode ? "Hover previews are off in Competitive mode" : "Play clips when you hover them"} onclick={() => (previews = !previews)}><Icon name="play" size={15} /></button>
      <label class="search"><Icon name="search" /><input id="library-search" type="search" placeholder="Search" title="Search (Ctrl+K)" bind:value={q} /></label>
    </div>

    <div class="scroll" bind:this={scroller} bind:clientWidth={width} bind:clientHeight={height} onscroll={(e) => { scroll = e.currentTarget.scrollTop; endHover(); }}>
      {#if !loading && filtered.length === 0}
        <div class="empty">
          <Icon name="film" size={32} />
          {#if constrained}
            <h2>No matches</h2>
            <button class="btn" onclick={reset}>Clear filters</button>
          {:else}
            <h2>No clips yet</h2>
            <p>Press <kbd>{store.status?.hotkeys.save_replay || "F8"}</kbd> in game to save the last {store.status?.replay.seconds ?? 30} seconds.<br />You can also drag videos here to import them.</p>
            <button class="btn primary" onclick={() => importFiles()}><Icon name="import" />Import videos</button>
          {/if}
        </div>
      {:else}
        <div class="canvas" style:height={grid.height + (selecting ? 85 : 0) + "px"}>
        {#each rows as g (g.top)}
          <div class="grid" class:labelled={g.labelled} style:top={g.top + "px"} style:gap={GAP + "px"} style:grid-template-columns={"repeat(" + grid.columns + ", minmax(0, 1fr))"}>
            {#each g.cells as { clip: c, label } (c.id)}
              <div class="cell">
              {#if g.labelled}<h3 class="day">{#if label}{label}<span>{c.game}</span>{/if}</h3>{/if}
              <div class="card-c" class:picked={selection.has(c.id)} role="button" tabindex="0" onclick={() => clickClip(c)} onkeydown={(e) => e.target === e.currentTarget && e.key === "Enter" && clickClip(c)} onmouseenter={() => c.kind !== "screenshot" && c.exists && startHover(c.id)} onmouseleave={endHover}>
                <div class="thumb">
                  {#if c.exists}
                    <img src={thumbUrl(c.id)} alt="" loading="lazy" decoding="async" draggable="false" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.opacity = "0")} />
                    {#if hoverId === c.id}<video src={mediaUrl(c)} muted autoplay loop playsinline></video>{/if}
                  {:else}
                    <div class="missing"><Icon name="alert" size={20} /><span>File missing</span></div>
                  {/if}
                  {#if c.kind !== "screenshot"}<span class="dur tabular">{duration(c.duration_ms)}</span>{/if}
                  {#if c.kind !== "replay"}<span class="kind">{kindLabel(c.kind)}</span>{/if}
                  {#if selecting}<span class="pick-box">{#if selection.has(c.id)}<Icon name="check" size={14} />{/if}</span>{/if}
                  <button class="fav" class:on={c.favorite} onclick={(e) => toggleFav(c, e)} aria-label="Favorite"><Icon name={c.favorite ? "starFill" : "star"} size={15} /></button>
                  <div class="quick">
                    {#if c.kind !== "screenshot" && c.exists}
                      <button title="Edit" onclick={(e) => (e.stopPropagation(), store.openEditor(c))}><Icon name="scissors" size={15} /></button>
                      <button title="TikTok / Shorts" onclick={(e) => (e.stopPropagation(), store.openEditor(c, true))}><Icon name="vertical" size={15} /></button>
                    {/if}
                    {#if c.exists}<button title="Send to phone" onclick={(e) => (e.stopPropagation(), store.openShare(c, "phone"))}><Icon name="phone" size={15} /></button>{/if}
                  </div>
                </div>
                <div class="body">
                  <div class="title" title={c.title}>{c.title}</div>
                  <div class="meta" title={when.format(c.created_at)}>
                    <Icon name="gamepad" size={13} /><span>{c.game || kindLabel(c.kind)}</span>
                    <i>•</i><b><Icon name={c.kind === "screenshot" ? "camera" : c.kind === "replay" ? "scissors" : "film"} size={12} />{day.format(c.created_at)}</b>
                    {#if c.bookmarks.length}<i>•</i><Icon name="bookmark" size={12} />{c.bookmarks.length}{/if}
                  </div>
                </div>
                {#if c.share_url}
                  <button class="foot shared" onclick={(e) => copyLink(c, e)}><Icon name="copy" size={14} />Copy Link</button>
                {:else}
                  <button class="foot" disabled={!c.exists} onclick={(e) => (e.stopPropagation(), store.openShare(c, "link"))}><Icon name="link" size={14} />Create Link</button>
                {/if}
              </div>
              </div>
            {/each}
          </div>
        {/each}
        </div>
      {/if}
    </div>
  </section>

  {#if selecting}
    <div class="selbar">
      <b>{selected.length} selected</b>
      {#if busy}
        Moving to Recycle Bin…
      {:else}
      <button class="btn sm ghost" onclick={() => { selected = filtered.map(c => c.id); confirmBulk = false; }}>Select all</button>
      <div class="spacer"></div>
      <button class="btn sm" disabled={!canCombine} onclick={combine}><Icon name="split" />Combine</button>
      {#if confirmBulk}
        <button class="btn sm danger" onclick={bulkDelete}>Confirm delete {selected.length}</button>
      {:else}
        <button class="btn sm danger" disabled={!selected.length} onclick={() => (confirmBulk = true)}><Icon name="trash" />Delete</button>
      {/if}
      <button class="btn sm ghost" onclick={endSelect}>Cancel</button>
      {/if}
    </div>
  {/if}

  {#if dragging}
    <div class="drop"><Icon name="import" size={32} /><h2>Drop videos to import</h2></div>
  {/if}
</div>

<style>
  .page {
    position: relative;
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .side {
    width: clamp(178px, 15vw, 208px);
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--bg-2);
    border-right: 1px solid var(--line);
  }
  .side-title { padding: 18px 18px 12px; }
  .side-title h1 { font-size: 19px; }
  .side > .import { width: auto; margin: 0 8px 8px; }
  .side-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 0 8px 12px;
  }
  .item {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 11px;
    height: 36px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: #e5e5e5;
    font-weight: 560;
    cursor: pointer;
    text-align: left;
  }
  .item span {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .item em {
    font-style: normal;
    font-size: 12.5px;
    color: var(--dim);
  }
  .item:hover {
    background: var(--raise);
  }
  .item.on {
    background: #2a2a2a;
    color: #fff;
  }
  .group {
    font-size: 11.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--dim);
    padding: 18px 10px 6px;
  }
  .storage {
    padding: 12px 16px 16px;
    border-top: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sbar {
    height: 5px;
    border-radius: 5px;
    background: #2a2a2a;
    overflow: hidden;
  }
  .sbar div {
    height: 100%;
    background: var(--accent);
  }
  .small {
    font-size: 12px;
  }
  .content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .toolbar { display: flex; align-items: center; gap: 4px; height: 54px; flex: none; padding: 0 18px; font-size: 13px; }
  .lbl { font-weight: 650; margin-right: 8px; }
  .toolbar select { width: auto; max-width: 132px; height: 32px; padding: 0 26px 0 10px; border-color: transparent; background-color: transparent; background-position: right 8px center; font-weight: 560; color: var(--text-2); cursor: pointer; text-overflow: ellipsis; }
  .toolbar select:hover, .toolbar select.set { background-color: var(--panel); color: #fff; }
  .toolbar option { background: #1a1a1a; }
  .total { color: var(--dim); white-space: nowrap; margin-right: 4px; }
  .tool { display: grid; place-items: center; flex: none; width: 32px; height: 32px; border: 0; border-radius: 7px; background: transparent; color: var(--text-2); cursor: pointer; }
  .tool:hover:not(:disabled) { background: var(--panel); color: #fff; }
  .tool:disabled { opacity: 0.35; cursor: default; }
  .tool.lit { color: var(--accent); }
  .search { display: flex; align-items: center; gap: 8px; width: clamp(120px, 16vw, 220px); height: 32px; margin-left: 8px; color: var(--dim); border-bottom: 1px solid var(--line-2); }
  .search:focus-within { border-color: #fff; color: #fff; }
  .search input { border: 0; border-radius: 0; background: transparent; min-width: 0; padding: 0; font-size: 13px; }
  .scroll { flex: 1; overflow-y: auto; overflow-anchor: none; margin: 0 6px 0 18px; padding-right: 2px; scrollbar-gutter: stable; }
  .canvas { position: relative; }
  .grid { position: absolute; width: 100%; display: grid; }
  .cell { min-width: 0; }
  .day { height: 34px; display: flex; align-items: center; gap: 7px; font-size: 14px; font-weight: 650; white-space: nowrap; }
  .day span { color: var(--dim); font-weight: 500; font-size: 13px; overflow: hidden; text-overflow: ellipsis; }
  .card-c { position: relative; border-radius: 6px; background: var(--panel); overflow: hidden; cursor: pointer; }
  .card-c:hover { background: #222; }
  .card-c:focus-visible { outline: none; }
  .card-c:focus-visible::after, .card-c.picked::after { content: ""; position: absolute; inset: 0; border: 2px solid var(--accent); border-radius: inherit; pointer-events: none; z-index: 3; }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
    background: #0e0e0e;
  }
  .thumb img,
  .thumb video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .missing {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    color: var(--faint);
    font-size: 12px;
  }
  .dur,
  .kind {
    position: absolute;
    bottom: 8px;
    padding: 2px 7px;
    border-radius: 6px;
    background: rgba(0, 0, 0, 0.78);
    font-size: 12px;
    font-weight: 650;
  }
  .dur {
    right: 8px;
  }
  .kind {
    left: 8px;
    color: var(--accent);
  }
  .fav {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 30px;
    height: 30px;
    border-radius: 8px;
    border: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.6);
    color: white;
    cursor: pointer;
    opacity: 0;
    transition: opacity var(--t);
  }
  .fav.on {
    opacity: 1;
    color: #fbbf24;
  }
  .card-c:hover .fav {
    opacity: 1;
  }
  .quick {
    position: absolute;
    top: 8px;
    left: 8px;
    display: flex;
    gap: 6px;
    opacity: 0;
    transition: opacity var(--t);
  }
  .card-c:hover .quick {
    opacity: 1;
  }
  .quick button {
    width: 30px;
    height: 30px;
    border-radius: 8px;
    border: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.65);
    color: white;
    cursor: pointer;
  }
  .quick button:hover {
    background: var(--accent);
    color: #000;
  }
  .pick-box {
    position: absolute;
    left: 8px;
    bottom: 8px;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    border: 2px solid white;
    background: rgba(0, 0, 0, 0.45);
    display: grid;
    place-items: center;
    color: white;
    z-index: 2;
  }
  .card-c.picked .pick-box {
    background: var(--accent);
    color: #000;
  }
  .body { height: 62px; padding: 10px 12px 0; }
  .title, .meta span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .title { font-weight: 650; font-size: 14px; }
  .meta { display: flex; align-items: center; gap: 5px; margin-top: 4px; font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; }
  .meta i { font-style: normal; opacity: 0.6; }
  .meta b { display: inline-flex; align-items: center; gap: 4px; font-weight: 500; }
  .meta b :global(.icon) { color: var(--ok); }
  .foot { display: flex; align-items: center; justify-content: center; gap: 7px; width: 100%; height: 36px; border: 0; border-top: 1px solid var(--line); background: transparent; color: var(--text-2); font-size: 13px; font-weight: 600; cursor: pointer; }
  .foot:hover:not(:disabled) { background: var(--raise); color: #fff; }
  .foot:disabled { opacity: 0.35; cursor: default; }
  .foot.shared { color: var(--accent); }
  .card-c:focus-within .quick, .card-c:focus-within .fav { opacity: 1; }
  @media (max-width: 1080px) {
    .lbl, .total { display: none; }
    .toolbar { padding: 0 12px; gap: 2px; }
    .toolbar select { max-width: 96px; }
    .scroll { margin-left: 12px; }
  }
  .selbar {
    position: absolute;
    left: 50%;
    bottom: 20px;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 520px;
    padding: 10px 12px 10px 18px;
    border-radius: 12px;
    background: #1c1c1c;
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    z-index: 6;
  }
  .drop {
    position: absolute;
    inset: 12px;
    border-radius: 16px;
    border: 2px dashed #fff;
    background: rgba(0, 0, 0, 0.85);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    z-index: 5;
  }
</style>
