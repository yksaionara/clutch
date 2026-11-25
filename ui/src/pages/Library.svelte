<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api, thumbUrl, mediaUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { duration, bytes, kindLabel } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import type { IconName } from "../lib/icons";

  let all = $state<Clip[]>([]);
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
    { id: "recordings", label: "Long recordings", icon: "record", match: (c) => c.kind === "session" || c.kind === "manual" },
    { id: "screenshots", label: "Screenshots", icon: "camera", match: (c) => c.kind === "screenshot" },
    { id: "exports", label: "Edits & exports", icon: "film", match: (c) => c.kind === "export" },
    { id: "imported", label: "Imported", icon: "import", match: (c) => c.kind === "import" },
  ];
  const collections: { id: string; label: string; icon: IconName; match: (c: Clip) => boolean }[] = [
    { id: "favorites", label: "Favorites", icon: "star", match: (c) => c.favorite },
    { id: "links", label: "Shared links", icon: "link", match: (c) => !!c.share_url },
  ];
  const matcher = (id: string) => [...views, ...collections].find((v) => v.id === id)?.match ?? (() => true);

  async function load() {
    try {
      const [clips, u] = await Promise.all([api.get<Clip[]>(`/api/clips?sort=${sort}&limit=5000`), api.get<any>("/api/storage").catch(() => null)]);
      all = clips;
      store.clips = clips;
      usage = u;
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    loading = false;
  }

  $effect(() => {
    void [sort, store.libraryTick];
    load();
  });

  const games = $derived.by(() => {
    const m = new Map<string, number>();
    for (const c of all) if (c.game) m.set(c.game, (m.get(c.game) ?? 0) + 1);
    return [...m.entries()].sort((a, b) => b[1] - a[1]);
  });

  const filtered = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    const m = matcher(view);
    return all.filter(
      (c) =>
        m(c) &&
        (!game || c.game === game) &&
        (!needle || c.title.toLowerCase().includes(needle) || c.game.toLowerCase().includes(needle) || c.tags.some((t) => t.toLowerCase().includes(needle))),
    );
  });

  /** Groups by calendar day (Medal style), labelled with the day's most common game. */
  const groups = $derived.by(() => {
    if (sort !== "newest" && sort !== "oldest") return [{ key: "all", label: "", game: "", clips: filtered }];
    const out: { key: string; label: string; game: string; clips: Clip[] }[] = [];
    for (const c of filtered) {
      const d = new Date(c.created_at);
      const key = d.toDateString();
      let g = out[out.length - 1];
      if (!g || g.key !== key) {
        const today = new Date().toDateString();
        const yday = new Date(Date.now() - 86_400_000).toDateString();
        const label = key === today ? "Today" : key === yday ? "Yesterday" : d.toLocaleDateString([], { month: "long", day: "numeric", year: d.getFullYear() === new Date().getFullYear() ? undefined : "numeric" });
        g = { key, label, game: "", clips: [] };
        out.push(g);
      }
      g.clips.push(c);
    }
    for (const g of out) {
      const counts = new Map<string, number>();
      for (const c of g.clips) if (c.game) counts.set(c.game, (counts.get(c.game) ?? 0) + 1);
      g.game = [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "";
    }
    return out;
  });

  async function toggleFav(c: Clip, e: MouseEvent) {
    e.stopPropagation();
    c.favorite = !c.favorite;
    await api.patch(`/api/clips/${c.id}`, { favorite: c.favorite });
  }

  async function importFiles(paths?: string[]) {
    const files = paths ?? ((await open({ multiple: true, title: "Import videos", filters: [{ name: "Videos", extensions: ["mp4", "mov", "m4v", "mkv", "webm"] }] })) as string[] | null);
    if (!files || files.length === 0) return;
    const r = await api.post<{ added: string[]; errors: string[] }>("/api/import", { paths: files });
    store.toast(`Imported ${r.added.length} video${r.added.length === 1 ? "" : "s"}${r.errors.length ? ` · ${r.errors.length} skipped` : ""}`, r.errors.length && !r.added.length ? "error" : "ok");
    load();
  }

  function clickClip(c: Clip) {
    if (!selecting) {
      store.openClip = c;
      return;
    }
    selected = selected.includes(c.id) ? selected.filter((x) => x !== c.id) : [...selected, c.id];
  }

  function endSelect() {
    selecting = false;
    selected = [];
    confirmBulk = false;
  }

  async function combine() {
    const ids = all.filter((c) => selected.includes(c.id)).sort((a, b) => a.created_at - b.created_at).map((c) => c.id);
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
    let n = 0;
    for (const id of selected) {
      try {
        await api.del(`/api/clips/${id}`);
        n++;
      } catch {}
    }
    store.toast(`Moved ${n} item${n === 1 ? "" : "s"} to the Recycle Bin`, "ok");
    endSelect();
    load();
  }

  async function copyLink(c: Clip, e: MouseEvent) {
    e.stopPropagation();
    await api.post("/api/clipboard", { text: c.share_url });
    store.toast("Link copied", "ok");
  }

  function startHover(id: string) {
    clearTimeout(hoverTimer);
    hoverTimer = window.setTimeout(() => (hoverId = id), 450);
  }
  function endHover() {
    clearTimeout(hoverTimer);
    hoverId = null;
  }

  onMount(async () => {
    unlisten = await getCurrentWebview().onDragDropEvent((ev) => {
      if (store.page !== "library") return;
      if (ev.payload.type === "over" || ev.payload.type === "enter") dragging = true;
      else if (ev.payload.type === "leave") dragging = false;
      else if (ev.payload.type === "drop") {
        dragging = false;
        importFiles(ev.payload.paths);
      }
    });
  });
  onDestroy(() => {
    unlisten?.();
    store.librarySearch = q;
  });

  const dayLabel = (ts: number) => new Date(ts).toLocaleDateString([], { month: "short", day: "numeric" });
</script>

<div class="page">
  <aside class="side">
    <div class="side-head"><h2>Library</h2></div>
    <div class="side-scroll">
      {#each views as v}
        {@const n = all.filter(v.match).length}
        {#if v.id === "all" || n}
          <button class="item" class:on={view === v.id && !game} onclick={() => ((view = v.id), (game = ""))}><Icon name={v.icon} /><span>{v.label}</span><em>{n}</em></button>
        {/if}
      {/each}
      <div class="group">Collections</div>
      {#each collections as v}
        <button class="item" class:on={view === v.id} onclick={() => ((view = v.id), (game = ""))}><Icon name={v.icon} /><span>{v.label}</span><em>{all.filter(v.match).length || ""}</em></button>
      {/each}
      {#if games.length}
        <div class="group">Games</div>
        {#each games as [g, n]}
          <button class="item" class:on={game === g} onclick={() => ((game = game === g ? "" : g), (view = "all"))}><Icon name="gamepad" /><span>{g}</span><em>{n}</em></button>
        {/each}
      {/if}
      <div class="group">Import</div>
      <button class="item" onclick={() => importFiles()}><Icon name="import" /><span>Browse your PC</span></button>
    </div>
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
      <span class="faint">Filters</span>
      <select bind:value={game} style="width:170px" title="Game">
        <option value="">All games</option>
        {#each games as [g]}<option value={g}>{g}</option>{/each}
      </select>
      <select bind:value={sort} style="width:150px" title="Sort">
        <option value="newest">Newest first</option>
        <option value="oldest">Oldest first</option>
        <option value="longest">Longest</option>
        <option value="largest">Largest</option>
        <option value="title">Title A–Z</option>
      </select>
      <button class="btn sm" class:on-select={selecting} onclick={() => (selecting ? endSelect() : (selecting = true))}><Icon name="check" />{selecting ? "Done" : "Select"}</button>
      <div class="spacer"></div>
      <span class="faint tabular">{filtered.length} items</span>
      <label class="search"><Icon name="search" /><input type="search" placeholder="Search" bind:value={q} /></label>
    </div>

    <div class="scroll">
      {#if !loading && filtered.length === 0}
        <div class="empty">
          <Icon name="film" size={32} />
          {#if q || game || view !== "all"}
            <h2>No matches</h2>
            <p>Try a different search or filter.</p>
          {:else}
            <h2>No clips yet</h2>
            <p>Press <kbd>{store.status?.hotkeys.save_replay || "F8"}</kbd> in game to save the last {store.status?.replay.seconds ?? 30} seconds.<br />You can also drag videos here to import them.</p>
          {/if}
        </div>
      {:else}
        {#each groups as g (g.key)}
          {#if g.label}<h3 class="day"><b>{g.label}</b>{#if g.game}<span>{g.game}</span>{/if}</h3>{/if}
          <div class="grid">
            {#each g.clips as c (c.id)}
              <div class="card-c" class:picked={selected.includes(c.id)} role="button" tabindex="0" onclick={() => clickClip(c)} onkeydown={(e) => e.key === "Enter" && clickClip(c)} onmouseenter={() => c.kind !== "screenshot" && c.exists && startHover(c.id)} onmouseleave={endHover}>
                <div class="thumb">
                  {#if c.exists}
                    <img src={thumbUrl(c.id)} alt="" loading="lazy" draggable="false" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.opacity = "0")} />
                    {#if hoverId === c.id}<video src={mediaUrl(c.id)} muted autoplay loop playsinline></video>{/if}
                  {:else}
                    <div class="missing"><Icon name="alert" size={20} /><span>File missing</span></div>
                  {/if}
                  {#if c.kind !== "screenshot"}<span class="dur tabular">{duration(c.duration_ms)}</span>{/if}
                  {#if c.kind !== "replay"}<span class="kind">{kindLabel(c.kind)}</span>{/if}
                  {#if selecting}<span class="pick-box">{#if selected.includes(c.id)}<Icon name="check" size={14} />{/if}</span>{/if}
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
                  <div class="title">{c.title}</div>
                  <div class="meta">
                    <Icon name="gamepad" size={13} /><span class="dotsep"></span>
                    <span class="ondev"><Icon name="monitor" size={12} />{c.exists ? "On Device" : "Missing"}</span><span class="dotsep"></span>
                    <span>{bytes(c.size)}</span><span class="dotsep"></span>
                    <span class="date"><Icon name="scissors" size={12} />{dayLabel(c.created_at)}</span>
                  </div>
                </div>
                <div class="foot">
                  {#if c.share_url}
                    <button class="fbtn" onclick={(e) => copyLink(c, e)}><Icon name="copy" size={15} />Copy Link</button>
                  {:else if c.exists}
                    <button class="fbtn" onclick={(e) => (e.stopPropagation(), store.openShare(c, "link"))}><Icon name="link" size={15} />Create Link</button>
                  {:else}
                    <span></span>
                  {/if}
                  {#if c.exists}<button class="fbtn icon" title="Send to phone" onclick={(e) => (e.stopPropagation(), store.openShare(c, "phone"))}><Icon name="phone" size={17} /></button>{/if}
                </div>
              </div>
            {/each}
          </div>
        {/each}
      {/if}
    </div>
  </section>

  {#if selecting}
    <div class="selbar fade-up">
      <b>{selected.length} selected</b>
      <div class="spacer"></div>
      <button class="btn sm" disabled={selected.length < 2} onclick={combine}><Icon name="split" />Combine into one video</button>
      {#if confirmBulk}
        <button class="btn sm danger" onclick={bulkDelete}>Confirm delete {selected.length}</button>
      {:else}
        <button class="btn sm danger" disabled={!selected.length} onclick={() => (confirmBulk = true)}><Icon name="trash" />Delete</button>
      {/if}
      <button class="btn sm ghost" onclick={endSelect}>Cancel</button>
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
    width: 262px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: #101010;
    border-radius: 12px 0 0 0;
  }
  .side-head {
    padding: 18px 16px 10px;
  }
  .side-head h2 {
    font-size: 18px;
    font-weight: 700;
  }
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
    background: #1a1a1a;
  }
  .item.on {
    background: #262626;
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
    background: #fff;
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
  .toolbar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 20px;
    font-size: 13px;
  }
  .toolbar select {
    height: 32px;
    padding-top: 4px;
    padding-bottom: 4px;
    background-color: #141414;
    border-color: transparent;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 200px;
    height: 32px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line-2);
    color: var(--faint);
  }
  .search input {
    border: 0;
    background: transparent;
    padding: 0;
  }
  .on-select {
    border-color: #fff;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 0 20px 28px;
  }
  .day {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 14px 0 10px;
    font-size: 16px;
  }
  .day span {
    font-weight: 500;
    font-size: 14px;
    color: var(--text-2);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 16px;
    margin-bottom: 18px;
  }
  .card-c {
    display: flex;
    flex-direction: column;
    border-radius: 10px;
    background: #161616;
    overflow: hidden;
    cursor: pointer;
    outline: none;
    transition: background var(--t);
  }
  .card-c:hover {
    background: #1c1c1c;
  }
  .card-c:focus-visible,
  .card-c.picked {
    box-shadow: 0 0 0 2px #fff;
  }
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
    background: #fff;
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
    background: #fff;
    color: #000;
  }
  .body {
    padding: 11px 12px 8px;
  }
  .title {
    font-weight: 650;
    font-size: 14px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: #e8e8e8;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 4px;
    font-size: 12.5px;
    color: var(--dim);
    white-space: nowrap;
    overflow: hidden;
  }
  .meta span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .dotsep {
    width: 3px;
    height: 3px;
    border-radius: 50%;
    background: #555;
  }
  .date :global(.icon) {
    color: var(--accent);
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 6px 6px;
    border-top: 1px solid #222;
    margin-top: 4px;
  }
  .fbtn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: #e5e5e5;
    font-weight: 560;
    cursor: pointer;
  }
  .fbtn:hover {
    background: #262626;
    color: #fff;
  }
  .fbtn.icon {
    width: 34px;
    justify-content: center;
    padding: 0;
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
