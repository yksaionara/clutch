<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api, thumbUrl, mediaUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { duration, relative, bytes, kindLabel } from "../lib/format";
  import Icon from "../components/Icon.svelte";

  let q = $state("");
  let kind = $state("");
  let game = $state("");
  let favorites = $state(false);
  let sort = $state("newest");
  let games = $state<{ game: string; count: number }[]>([]);
  let loading = $state(true);
  let hoverId = $state<string | null>(null);
  let dragging = $state(false);
  let selecting = $state(false);
  let selected = $state<string[]>([]);
  let confirmBulk = $state(false);
  let hoverTimer: number | undefined;
  let searchTimer: number | undefined;
  let unlisten: (() => void) | undefined;

  const kinds = [
    { id: "", label: "All" },
    { id: "replay", label: "Clips" },
    { id: "session", label: "Sessions" },
    { id: "manual", label: "Recordings" },
    { id: "export", label: "Exports" },
    { id: "screenshot", label: "Screenshots" },
  ];

  async function load() {
    const p = new URLSearchParams({ q, kind, game, sort, favorites: favorites ? "1" : "0" });
    try {
      const [clips, g] = await Promise.all([api.get<Clip[]>(`/api/clips?${p}`), api.get<{ game: string; count: number }[]>("/api/games")]);
      store.clips = clips;
      games = g.filter((x) => x.game);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    loading = false;
  }

  $effect(() => {
    // Re-query whenever a filter changes or the service reports library changes.
    void [kind, game, favorites, sort, store.libraryTick];
    load();
  });

  function onSearch() {
    clearTimeout(searchTimer);
    searchTimer = window.setTimeout(load, 220);
  }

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
    // Keep chronological order (oldest first) for montages.
    const ids = store.clips.filter((c) => selected.includes(c.id)).sort((a, b) => a.created_at - b.created_at).map((c) => c.id);
    try {
      await api.post("/api/combine", { clip_ids: ids, output: { codec: "h264", quality: "high" } });
      store.toast(`Combining ${ids.length} clips. Progress is on the Share page.`, "ok");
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
  onDestroy(() => unlisten?.());

  const totalSize = $derived(store.clips.reduce((a, c) => a + (c.exists ? c.size : 0), 0));
</script>

<div class="page">
  <header>
    <div>
      <h1>Library</h1>
      <div class="muted sub tabular">{store.clips.length} items · {bytes(totalSize)}</div>
    </div>
    <div class="spacer"></div>
    <label class="search">
      <Icon name="search" />
      <input type="search" placeholder="Search clips, games, tags…" bind:value={q} oninput={onSearch} />
    </label>
    <select bind:value={sort} style="width:150px">
      <option value="newest">Newest first</option>
      <option value="oldest">Oldest first</option>
      <option value="longest">Longest</option>
      <option value="largest">Largest</option>
      <option value="title">Title A–Z</option>
    </select>
    <button class="btn" class:on-select={selecting} onclick={() => (selecting ? endSelect() : (selecting = true))}><Icon name="check" />{selecting ? "Done" : "Select"}</button>
    <button class="btn" onclick={() => importFiles()}><Icon name="import" />Import</button>
  </header>

  <div class="filters">
    {#each kinds as k}
      <button class="chip" class:on={kind === k.id} onclick={() => (kind = k.id)}>{k.label}</button>
    {/each}
    <span class="sep"></span>
    <button class="chip" class:on={favorites} onclick={() => (favorites = !favorites)}><Icon name={favorites ? "starFill" : "star"} size={13} />Favorites</button>
    {#each games as g}
      <button class="chip" class:on={game === g.game} onclick={() => (game = game === g.game ? "" : g.game)}>{g.game} <span class="faint">{g.count}</span></button>
    {/each}
  </div>

  <div class="scroll">
    {#if !loading && store.clips.length === 0}
      <div class="empty">
        <div class="hero-icon"><Icon name="bolt" size={28} /></div>
        {#if q || kind || game || favorites}
          <h2>No matches</h2>
          <p>Try a different search or filter.</p>
        {:else}
          <h2>No clips yet</h2>
          <p>Press <kbd>{store.status?.hotkeys.save_replay || "F8"}</kbd> in game to save the last {store.status?.replay.seconds ?? 30} seconds.<br />Clips appear here instantly. You can also drag videos in to import them.</p>
        {/if}
      </div>
    {:else}
      <div class="grid">
        {#each store.clips as c (c.id)}
          <div class="clip fade-up" class:picked={selected.includes(c.id)} role="button" tabindex="0" onclick={() => clickClip(c)} onkeydown={(e) => e.key === "Enter" && clickClip(c)} onmouseenter={() => c.kind !== "screenshot" && c.exists && startHover(c.id)} onmouseleave={endHover}>
            <div class="thumb">
              {#if c.exists}
                <img src={thumbUrl(c.id)} alt="" loading="lazy" draggable="false" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.opacity = "0")} />
                {#if hoverId === c.id}
                  <video src={mediaUrl(c.id)} muted autoplay loop playsinline></video>
                {/if}
              {:else}
                <div class="missing"><Icon name="alert" size={20} /><span>File missing</span></div>
              {/if}
              {#if c.kind !== "screenshot"}<span class="dur tabular">{duration(c.duration_ms)}</span>{/if}
              {#if c.kind !== "replay"}<span class="kind">{kindLabel(c.kind)}</span>{/if}
              {#if selecting}<span class="pick-box">{#if selected.includes(c.id)}<Icon name="check" size={14} />{/if}</span>{/if}
              <button class="fav" class:on={c.favorite} onclick={(e) => toggleFav(c, e)} aria-label="Favorite"><Icon name={c.favorite ? "starFill" : "star"} size={15} /></button>
              <div class="quick">
                {#if c.kind !== "screenshot" && c.exists}
                  <button title="Edit" onclick={(e) => { e.stopPropagation(); store.openEditor(c); }}><Icon name="scissors" size={15} /></button>
                  <button title="TikTok / Shorts" onclick={(e) => { e.stopPropagation(); store.openEditor(c, true); }}><Icon name="vertical" size={15} /></button>
                {/if}
                {#if c.exists}
                  <button title="Send to phone" onclick={(e) => { e.stopPropagation(); store.openShare(c, "phone"); }}><Icon name="phone" size={15} /></button>
                {/if}
              </div>
            </div>
            <div class="meta">
              <div class="title">{c.title}</div>
              <div class="info muted">
                <span>{c.game || "Unknown"}</span>
                <span class="faint">·</span>
                <span>{relative(c.created_at)}</span>
                {#if c.share_url}<span class="link-badge" title="Has a share link"><Icon name="link" size={12} /></span>{/if}
              </div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>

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
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 22px 28px 12px;
  }
  .sub {
    font-size: 12.5px;
    margin-top: 2px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 300px;
    padding: 0 11px;
    height: 36px;
    border-radius: 10px;
    border: 1px solid var(--line);
    background: var(--bg-2);
    color: var(--faint);
  }
  .search:focus-within {
    border-color: rgba(139, 92, 246, 0.7);
  }
  .search input {
    border: 0;
    background: transparent;
    padding: 0;
  }
  .filters {
    display: flex;
    gap: 8px;
    padding: 0 28px 14px;
    overflow-x: auto;
    flex: none;
  }
  .filters::-webkit-scrollbar {
    height: 0;
  }
  .sep {
    width: 1px;
    background: var(--line);
    margin: 4px 4px;
    flex: none;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 4px 28px 28px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    gap: 18px;
  }
  .clip {
    cursor: pointer;
    border-radius: 14px;
    outline: none;
  }
  .clip:focus-visible .thumb {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
    border-radius: 14px;
    overflow: hidden;
    background: var(--panel-2);
    border: 1px solid var(--line);
    transition: transform var(--t) var(--ease), border-color var(--t), box-shadow var(--t);
  }
  .clip:hover .thumb {
    border-color: var(--line-2);
    transform: translateY(-2px);
    box-shadow: 0 12px 30px rgba(0, 0, 0, 0.35);
  }
  .thumb img,
  .thumb video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    transition: opacity var(--t);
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
    background: rgba(0, 0, 0, 0.72);
    font-size: 11.5px;
    font-weight: 600;
  }
  .dur {
    right: 8px;
  }
  .kind {
    left: 8px;
    color: #cbb8ff;
  }
  .fav {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 30px;
    height: 30px;
    border-radius: 9px;
    border: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.55);
    color: white;
    cursor: pointer;
    opacity: 0;
    transition: opacity var(--t);
  }
  .fav.on {
    opacity: 1;
    color: #fbbf24;
  }
  .clip:hover .fav {
    opacity: 1;
  }
  .quick {
    position: absolute;
    top: 8px;
    left: 8px;
    display: flex;
    gap: 6px;
    opacity: 0;
    transform: translateY(-4px);
    transition: all var(--t) var(--ease);
  }
  .clip:hover .quick {
    opacity: 1;
    transform: none;
  }
  .quick button {
    width: 30px;
    height: 30px;
    border-radius: 9px;
    border: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.6);
    color: white;
    cursor: pointer;
  }
  .quick button:hover {
    background: var(--accent);
  }
  .meta {
    padding: 9px 3px 0;
  }
  .title {
    font-weight: 600;
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .info {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    margin-top: 1px;
  }
  .link-badge {
    display: inline-flex;
    color: var(--accent-2);
  }
  .hero-icon {
    width: 64px;
    height: 64px;
    border-radius: 20px;
    display: grid;
    place-items: center;
    background: var(--grad);
    color: white;
    box-shadow: 0 10px 40px rgba(124, 58, 237, 0.35);
    margin-bottom: 6px;
  }
  .empty p {
    max-width: 420px;
    line-height: 1.7;
  }
  .on-select {
    border-color: var(--accent);
    color: #ddd0ff;
  }
  .clip.picked .thumb {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .pick-box {
    position: absolute;
    left: 8px;
    bottom: 8px;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    border: 2px solid white;
    background: rgba(0, 0, 0, 0.45);
    display: grid;
    place-items: center;
    color: white;
    z-index: 2;
  }
  .clip.picked .pick-box {
    background: var(--accent);
    border-color: var(--accent);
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
    border-radius: 14px;
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    z-index: 6;
  }
  .drop {
    position: absolute;
    inset: 12px;
    border-radius: 20px;
    border: 2px dashed rgba(139, 92, 246, 0.7);
    background: rgba(11, 11, 16, 0.85);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: #cbb8ff;
    z-index: 5;
  }
</style>
