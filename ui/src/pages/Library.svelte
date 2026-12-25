<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api, thumbUrl, mediaUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { clipTitle, duration, bytes, kindLabel } from "../lib/format";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { glide, ms } from "../lib/motion";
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
    { id: "all", label: "All", icon: "library", match: () => true },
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
    if (!previews || store.openClip || store.shareClip || store.inMatch || selecting) endHover();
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
  $effect(() => { store.selecting = selecting; });

  // Cards rise in one after another when the list is new, but not while scrolling through it.
  let entering = $state(true);
  let enterTimer: number | undefined;
  $effect(() => {
    void [loading, sort, view, game, period, location];
    entering = true;
    clearTimeout(enterTimer);
    enterTimer = window.setTimeout(() => (entering = false), 900);
  });

  // The title makes room once you scroll.
  let tight = $state(false);
  $effect(() => {
    if (scroll > 90 && grid.height > height + 300) tight = true;
    else if (scroll < 8) tight = false;
  });
  const missing = $derived(all.filter((c) => !c.exists).length);
  const summary = $derived([`${all.length.toLocaleString()}${all.length === 5000 ? "+" : ""} item${all.length === 1 ? "" : "s"}`, usage && bytes(usage.clips_bytes), usage?.disk_total && `${bytes(usage.disk_free)} free`].filter(Boolean).join("  ·  "));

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

  function clickClip(c: Clip, e: Event) {
    if (busy) return;
    if (!selecting) {
      endHover();
      store.view(c, (e.currentTarget as HTMLElement).querySelector<HTMLElement>(".thumb"));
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
    if (!previews || store.inMatch || selecting || document.hidden || store.openClip || store.shareClip) return;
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
    clearTimeout(enterTimer);
    store.selecting = false;
    store.libraryResults = [];
    store.librarySearch = q;
  });

  const day = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
  const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
</script>

<svelte:document onvisibilitychange={endHover} />
<svelte:window onblur={endHover} />

<div class="page">
  <header class:tight>
    <div class="headline">
      <h1>Library</h1>
      <button class="sum" title="Storage settings" onclick={() => store.openSettings("storage")}>{summary}</button>
      <div class="spacer"></div>
      <label class="search"><Icon name="search" size={17} /><input id="library-search" type="search" placeholder="Search clips, games, tags" title="Search (Ctrl+K)" bind:value={q} /></label>
      <button class="btn" onclick={() => importFiles()}><Icon name="import" />Import</button>
    </div>
    <div class="filters">
      <div class="tabs glide" use:glide={[view, all.length]}>
        {#each views as v}
          {@const n = all.filter(v.match).length}
          {#if v.id === "all" || v.id === "clips" || n}
            <button class:on={view === v.id} aria-pressed={view === v.id} onclick={() => (view = v.id)}>{v.label}<em>{n.toLocaleString()}</em></button>
          {/if}
        {/each}
        {#each collections as v}
          {@const n = all.filter(v.match).length}
          {#if n || view === v.id || v.id === "favorites"}
            <button class:on={view === v.id} aria-pressed={view === v.id} onclick={() => (view = v.id)}><Icon name={v.icon} size={14} />{v.label}{#if n}<em>{n.toLocaleString()}</em>{/if}</button>
          {/if}
        {/each}
      </div>
      <div class="spacer"></div>
      <select bind:value={game} title="Game" class:set={!!game}>
        <option value="">All games</option>
        {#each games as [g, n]}<option value={g}>{g} ({n})</option>{/each}
      </select>
      <select bind:value={period} title="Date captured" class:set={!!period}>
        <option value={0}>Any time</option>
        <option value={1}>Last 24 hours</option>
        <option value={7}>Last 7 days</option>
        <option value={30}>Last 30 days</option>
        <option value={90}>Last 90 days</option>
      </select>
      {#if missing || location}
        <select bind:value={location} title="File location" class:set={!!location}>
          <option value="">Everywhere</option>
          <option value="local">On this PC</option>
          <option value="missing">Missing</option>
        </select>
      {/if}
      <select bind:value={sort} title="Sort">
        <option value="newest">Newest</option>
        <option value="oldest">Oldest</option>
        <option value="longest">Longest</option>
        <option value="largest">Largest</option>
        <option value="title">Title A–Z</option>
      </select>
      {#if constrained}<button class="tool" title="Clear filters" aria-label="Clear filters" onclick={reset}><Icon name="x" /></button>{/if}
      <span class="sep"></span>
      <button class="tool" class:lit={selecting} aria-pressed={selecting} aria-label="Select several" title={selecting ? "Stop selecting" : "Select several"} onclick={() => (selecting ? endSelect() : (selecting = true))}><Icon name="check" size={17} /></button>
      <button class="tool" class:lit={compact} aria-pressed={compact} aria-label="Smaller cards" title="Smaller cards" onclick={() => (compact = !compact)}><Icon name="library" size={17} /></button>
      <button class="tool" disabled={store.inMatch} class:lit={previews && !store.inMatch} aria-pressed={previews && !store.inMatch} aria-label="Hover previews" title={store.inMatch ? "Hover previews are paused while you play in Competitive mode" : "Play clips when you hover them"} onclick={() => (previews = !previews)}><Icon name="play" size={15} /></button>
    </div>
  </header>

  <div class="scroll" bind:this={scroller} onscroll={(e) => { scroll = e.currentTarget.scrollTop; endHover(); }} bind:clientHeight={height}>
    <div class="measure" bind:clientWidth={width}></div>
    {#if !loading && filtered.length === 0}
      <div class="empty fade-up">
        <Icon name="film" size={40} />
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
      <div class="canvas" class:entering class:selecting style:height={grid.height + "px"}>
        {#each rows as g, r (g.top)}
          <div class="grid" style:top={g.top + "px"} style:gap={GAP + "px"} style:grid-template-columns={"repeat(" + grid.columns + ", minmax(0, 1fr))"}>
            {#each g.cells as { clip: c, label }, i (c.id)}
              <div class="cell" style:--i={Math.min(20, r * 2 + i)}>
                {#if g.labelled}<h3 class="day">{label}</h3>{/if}
                <div class="card-c" class:picked={selection.has(c.id)} class:gone={!c.exists} role="button" tabindex="0" onclick={(e) => clickClip(c, e)} onkeydown={(e) => e.target === e.currentTarget && e.key === "Enter" && clickClip(c, e)} onmouseenter={() => c.kind !== "screenshot" && c.exists && startHover(c.id)} onmouseleave={endHover}>
                  <div class="thumb" data-clip={c.id}>
                    {#if c.exists}
                      <img src={thumbUrl(c.id)} alt="" loading="lazy" decoding="async" draggable="false" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.opacity = "0")} />
                      {#if hoverId === c.id}<video src={mediaUrl(c)} muted autoplay loop playsinline></video>{/if}
                    {:else}
                      <div class="missing"><Icon name="alert" size={20} /><span>File missing</span></div>
                    {/if}
                    {#if c.kind !== "screenshot"}<span class="dur tabular">{duration(c.duration_ms)}</span>{/if}
                    {#if c.kind !== "replay" && !selecting}<span class="kind">{kindLabel(c.kind)}</span>{/if}
                    {#if selecting}<span class="pick-box">{#if selection.has(c.id)}<Icon name="check" size={14} />{/if}</span>
                    {:else}
                      <div class="quick">
                        {#if c.kind !== "screenshot" && c.exists}
                          <button title="Edit" aria-label="Edit" onclick={(e) => (e.stopPropagation(), store.openEditor(c))}><Icon name="scissors" size={15} /></button>
                        {/if}
                        {#if c.exists}<button title="Send to phone" aria-label="Send to phone" onclick={(e) => (e.stopPropagation(), store.openShare(c, "phone"))}><Icon name="phone" size={15} /></button>{/if}
                        {#if c.share_url}<button class="shared" title="Copy link" aria-label="Copy link" onclick={(e) => copyLink(c, e)}><Icon name="link" size={15} /></button>
                        {:else if c.exists}<button title="Create link" aria-label="Create link" onclick={(e) => (e.stopPropagation(), store.openShare(c, "link"))}><Icon name="link" size={15} /></button>{/if}
                      </div>
                      <button class="fav" class:on={c.favorite} onclick={(e) => toggleFav(c, e)} aria-label="Favorite" aria-pressed={c.favorite}><Icon name={c.favorite ? "starFill" : "star"} size={16} /></button>
                    {/if}
                  </div>
                  <div class="title" title={c.title}>{clipTitle(c)}</div>
                  <div class="meta" title={when.format(c.created_at)}>
                    <span>{c.game || kindLabel(c.kind)}</span><i>·</i>{day.format(c.created_at)}
                    {#if c.bookmarks.length}<i>·</i><Icon name="bookmark" size={12} />{c.bookmarks.length}{/if}
                    {#if c.share_url}<i>·</i><Icon name="link" size={12} />{/if}
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/each}
      </div>
    {/if}
  </div>

  {#if selecting}
    <div class="selbar" transition:fly={{ y: 90, duration: ms(420), easing: cubicOut }}>
      <b class="tabular">{selected.length} selected</b>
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
  .page { position: relative; display: flex; flex-direction: column; height: 100%; min-height: 0; }
  header { flex: none; padding: 14px 28px 10px; }
  .headline { display: flex; align-items: center; gap: 12px; height: 56px; transition: height 420ms var(--ease); }
  h1 { font-size: 40px; transform-origin: 0 60%; transition: transform 420ms var(--ease); }
  .tight .headline { height: 40px; }
  .tight h1 { transform: scale(0.5); }
  .sum { align-self: center; padding: 6px 10px; border: 0; border-radius: 9px; background: none; color: var(--dim); font-size: 13px; white-space: pre; cursor: pointer; transition: transform 420ms var(--ease), color var(--t); }
  .sum:hover { color: var(--text); }
  .tight .sum { transform: translateX(-74px); }
  .search { display: flex; align-items: center; gap: 10px; width: clamp(170px, 24vw, 320px); height: 38px; padding: 0 14px; border-radius: 12px; background: var(--panel); color: var(--dim); transition: width 420ms var(--ease), background var(--t), color var(--t), box-shadow var(--t); }
  .search:focus-within { width: clamp(200px, 32vw, 420px); background: var(--bg); color: var(--text); box-shadow: 0 0 0 2px var(--accent-line); }
  .search input { height: 100%; min-width: 0; padding: 0; border: 0; background: none; box-shadow: none; }
  .filters { display: flex; align-items: center; gap: 2px; height: 46px; }
  .tabs { display: flex; gap: 2px; min-width: 0; margin-left: -12px; overflow-x: auto; scrollbar-width: none; }
  .tabs::-webkit-scrollbar { display: none; }
  .tabs button { display: flex; align-items: center; gap: 7px; flex: none; height: 34px; padding: 0 12px; border: 0; border-radius: 10px; background: none; color: var(--dim); font-weight: 600; cursor: pointer; transition: color var(--t); }
  .tabs button:hover, .tabs button.on { color: var(--text); }
  .tabs em { font-style: normal; font-size: 12px; font-weight: 500; color: var(--faint); }
  .filters select { flex: none; width: auto; max-width: 150px; height: 34px; padding: 0 28px 0 10px; border-color: transparent; background-color: transparent; background-position: right 9px center; font-weight: 560; color: var(--text-2); cursor: pointer; text-overflow: ellipsis; }
  .filters select:hover { background-color: var(--panel); }
  .filters select.set { background-color: var(--accent-soft); color: var(--accent-text); }
  .sep { width: 1px; height: 18px; margin: 0 6px; background: var(--line-2); }
  .tool { display: grid; place-items: center; flex: none; width: 34px; height: 34px; border: 0; border-radius: 10px; background: none; color: var(--dim); cursor: pointer; transition: background var(--t), color var(--t), transform 420ms var(--spring); }
  .tool:hover:not(:disabled) { background: var(--panel); color: var(--text); }
  .tool:active:not(:disabled) { transform: scale(0.88); }
  .tool:disabled { opacity: 0.35; cursor: default; }
  .tool.lit { color: var(--accent-text); }

  .scroll { position: relative; flex: 1; min-height: 0; overflow-y: auto; overflow-anchor: none; padding: 4px 18px 100px 28px; scrollbar-gutter: stable; }
  .measure { height: 0; }
  .canvas { position: relative; }
  .grid { position: absolute; width: 100%; display: grid; }
  .cell { min-width: 0; }
  .entering .cell { animation: rise 560ms calc(var(--i) * 24ms) var(--ease) both; }
  @keyframes rise { from { opacity: 0; transform: translateY(26px) scale(0.97); } }
  .day { height: 44px; padding-top: 10px; font-size: 17px; font-weight: 650; white-space: nowrap; }
  .card-c { cursor: pointer; outline: none; }
  .thumb { position: relative; aspect-ratio: 16 / 9; overflow: hidden; border-radius: 14px; background: var(--panel); transition: transform 520ms var(--spring), box-shadow 320ms var(--ease); }
  .card-c:hover .thumb { transform: translateY(-4px); box-shadow: 0 16px 34px rgba(0, 0, 0, 0.4); }
  :global(.light) .card-c:hover .thumb { box-shadow: 0 14px 30px rgba(0, 0, 0, 0.18); }
  .card-c:active .thumb { transform: scale(0.98); }
  .card-c:focus-visible .thumb, .picked .thumb { box-shadow: 0 0 0 2px var(--bg), 0 0 0 5px var(--accent-text) !important; }
  .selecting .card-c:not(.picked) .thumb { opacity: 0.62; }
  .picked .thumb { transform: scale(0.965) !important; }
  .thumb img, .thumb video { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; transition: transform 900ms var(--ease); }
  .thumb video { animation: appear 260ms both; }
  @keyframes appear { from { opacity: 0; } }
  .card-c:hover .thumb img { transform: scale(1.045); }
  .missing { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; color: var(--faint); font-size: 12px; }
  .dur, .kind { position: absolute; bottom: 9px; padding: 2px 7px; border-radius: 7px; background: rgba(0, 0, 0, 0.72); color: #fff; font-size: 12px; font-weight: 650; }
  .dur { right: 9px; }
  .kind { left: 9px; }
  .fav, .quick button { display: grid; place-items: center; width: 32px; height: 32px; border: 0; border-radius: 10px; background: rgba(0, 0, 0, 0.66); color: #fff; cursor: pointer; }
  .fav { position: absolute; top: 9px; right: 9px; opacity: 0; transition: opacity var(--t), transform 420ms var(--spring); }
  .fav.on { opacity: 1; color: #fbbf24; }
  .fav:active { transform: scale(0.75); }
  .fav.on :global(.icon) { animation: pop 460ms var(--spring); }
  @keyframes pop { from { transform: scale(0.4) rotate(-40deg); } }
  .quick { position: absolute; top: 9px; left: 9px; display: flex; gap: 6px; }
  .quick button { opacity: 0; transform: translateY(-8px); transition: opacity var(--t), transform 460ms var(--spring), background var(--t), color var(--t); }
  .quick button:nth-child(2) { transition-delay: 25ms; }
  .quick button:nth-child(3) { transition-delay: 50ms; }
  .quick button:nth-child(4) { transition-delay: 75ms; }
  .card-c:hover .quick button, .card-c:focus-within .quick button { opacity: 1; transform: none; }
  .card-c:hover .fav, .card-c:focus-within .fav { opacity: 1; }
  .quick button:hover { background: #fff; color: #000; }
  .pick-box { position: absolute; left: 10px; top: 10px; width: 26px; height: 26px; border-radius: 9px; border: 2px solid #fff; background: rgba(0, 0, 0, 0.4); display: grid; place-items: center; transition: background var(--t), border-color var(--t); }
  .picked .pick-box { border-color: var(--accent); background: var(--accent); color: var(--accent-ink); }
  .title, .meta span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .title { margin: 10px 2px 0; font-weight: 650; font-size: 14.5px; line-height: 22px; }
  .meta { display: flex; align-items: center; gap: 5px; margin: 0 2px; height: 20px; font-size: 12.5px; color: var(--dim); white-space: nowrap; overflow: hidden; }
  .meta i { font-style: normal; }

  .selbar { position: fixed; left: 50%; translate: -50% 0; bottom: 18px; z-index: 30; display: flex; align-items: center; gap: 8px; min-width: 540px; height: 56px; padding: 0 12px 0 22px; border-radius: 20px; background: var(--panel-2); border: 1px solid var(--line-2); box-shadow: var(--shadow); }
  .drop { position: absolute; inset: 12px; z-index: 5; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; border-radius: 22px; border: 2px dashed var(--accent-text); background: color-mix(in srgb, var(--bg) 88%, transparent); animation: appear 180ms both; }
  @media (max-width: 1100px) { header { padding-inline: 20px; } .scroll { padding-left: 20px; padding-right: 10px; } .sum { display: none; } .tabs em { display: none; } .filters select { max-width: 104px; } }
</style>
