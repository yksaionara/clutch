<script lang="ts">
  import { api, mediaUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { duration, bytes, dateTime, kindLabel, timecode } from "../lib/format";
  import Icon from "../components/Icon.svelte";

  const clip = store.openClip as Clip;
  let title = $state(clip.title);
  let game = $state(clip.game);
  let description = $state(clip.description);
  let tags = $state(clip.tags.join(", "));
  let favorite = $state(clip.favorite);
  let confirmDelete = $state(false);
  let video: HTMLVideoElement | undefined = $state();
  const isShot = clip.kind === "screenshot";

  function close() {
    store.openClip = null;
  }

  async function save(field: string) {
    const body: Record<string, unknown> = {};
    if (field === "title") body.title = title.trim() || clip.title;
    if (field === "game") body.game = game.trim();
    if (field === "description") body.description = description;
    if (field === "tags")
      body.tags = tags
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
    await api.patch(`/api/clips/${clip.id}`, body);
  }

  async function fav() {
    favorite = !favorite;
    await api.patch(`/api/clips/${clip.id}`, { favorite });
  }

  async function action(path: string, msg?: string) {
    try {
      await api.post(`/api/clips/${clip.id}/${path}`);
      if (msg) store.toast(msg, "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  async function copyLink() {
    if (!clip.share_url) return;
    await api.post("/api/clipboard", { text: clip.share_url });
    store.toast("Link copied", "ok");
  }

  async function del() {
    try {
      await api.del(`/api/clips/${clip.id}`);
      store.toast("Moved to the Recycle Bin", "ok");
      close();
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  function seek(ms: number) {
    if (video) {
      video.currentTime = ms / 1000;
      video.play();
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && close()} />

<div class="overlay" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="panel fade-up">
    <div class="media">
      {#if !clip.exists}
        <div class="missing"><Icon name="alert" size={28} /><p>The file for this clip was moved or deleted.</p><code class="selectable">{clip.path}</code></div>
      {:else if isShot}
        <img src={mediaUrl(clip.id)} alt={clip.title} />
      {:else}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video bind:this={video} src={mediaUrl(clip.id)} controls autoplay playsinline></video>
        {#if clip.bookmarks.length}
          <div class="marks">
            <span class="muted">Bookmarks</span>
            {#each clip.bookmarks as b}
              <button class="chip" onclick={() => seek(b)}><Icon name="bookmark" size={12} />{timecode(b / 1000)}</button>
            {/each}
          </div>
        {/if}
      {/if}
    </div>
    <aside>
      <div class="top">
        <span class="badge accent">{kindLabel(clip.kind)}</span>
        <div class="spacer"></div>
        <button class="btn ghost icon sm" class:faved={favorite} onclick={fav} aria-label="Favorite"><Icon name={favorite ? "starFill" : "star"} /></button>
        <button class="btn ghost icon sm" onclick={close} aria-label="Close"><Icon name="x" /></button>
      </div>
      <input class="title-input" bind:value={title} onblur={() => save("title")} onkeydown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()} />
      <div class="muted small">{dateTime(clip.created_at)}</div>

      {#if !isShot && clip.exists}
        <div class="actions">
          <button class="btn primary" onclick={() => store.openEditor(clip)}><Icon name="scissors" />Edit</button>
          <button class="btn" onclick={() => store.openEditor(clip, true)}><Icon name="vertical" />TikTok</button>
        </div>
      {/if}
      {#if clip.exists}
        <div class="actions">
          <button class="btn" onclick={() => store.openShare(clip, "phone")}><Icon name="phone" />Send to phone</button>
          <button class="btn" onclick={() => store.openShare(clip, "link")}><Icon name="link" />{clip.share_url ? "Link" : "Create link"}</button>
        </div>
      {/if}
      {#if clip.share_url}
        <button class="share-url" onclick={copyLink} title="Copy link"><Icon name="globe" size={14} /><span>{clip.share_url}</span><Icon name="copy" size={14} /></button>
      {/if}

      <div class="fields">
        <label>Game<input bind:value={game} onblur={() => save("game")} /></label>
        <label>Tags<input bind:value={tags} placeholder="ace, ranked, funny" onblur={() => save("tags")} /></label>
        <label>Description<textarea bind:value={description} rows="3" placeholder="What happened?" onblur={() => save("description")}></textarea></label>
      </div>

      <div class="specs">
        {#if !isShot}<div><span>Duration</span><b class="tabular">{duration(clip.duration_ms)}</b></div>{/if}
        <div><span>Resolution</span><b>{clip.width}×{clip.height}{clip.fps ? ` · ${Math.round(clip.fps)} fps` : ""}</b></div>
        {#if clip.codec}<div><span>Codec</span><b>{clip.codec.toUpperCase()}</b></div>{/if}
        <div><span>Size</span><b>{bytes(clip.size)}</b></div>
        {#if clip.tracks.length > 1}<div><span>Audio tracks</span><b>{clip.tracks.join(" · ")}</b></div>{/if}
      </div>

      <div class="spacer"></div>
      <div class="foot">
        <button class="btn sm ghost" onclick={() => action("reveal")} disabled={!clip.exists}><Icon name="folder" />Show in folder</button>
        <button class="btn sm ghost" onclick={() => action("copy-file", "File copied — paste it into Discord or anywhere")} disabled={!clip.exists}><Icon name="copy" />Copy file</button>
        {#if confirmDelete}
          <button class="btn sm danger" onclick={del}>Confirm delete</button>
        {:else}
          <button class="btn sm ghost danger" onclick={() => (confirmDelete = true)}><Icon name="trash" />Delete</button>
        {/if}
      </div>
    </aside>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 46px 0 0 0;
    z-index: 40;
    background: rgba(5, 5, 9, 0.7);
    backdrop-filter: blur(6px);
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .panel {
    width: min(1280px, 100%);
    height: min(760px, 100%);
    display: flex;
    background: var(--panel);
    border: 1px solid var(--line-2);
    border-radius: 20px;
    overflow: hidden;
    box-shadow: var(--shadow);
  }
  .media {
    flex: 1;
    min-width: 0;
    background: #000;
    display: flex;
    flex-direction: column;
    justify-content: center;
  }
  .media video,
  .media img {
    width: 100%;
    flex: 1;
    min-height: 0;
    object-fit: contain;
    background: #000;
  }
  .marks {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    background: var(--bg);
    border-top: 1px solid var(--line);
    overflow-x: auto;
  }
  .missing {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    color: var(--dim);
    padding: 40px;
    text-align: center;
  }
  aside {
    width: 360px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 18px;
    border-left: 1px solid var(--line);
    overflow-y: auto;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .faved {
    color: #fbbf24;
  }
  .title-input {
    font-family: var(--font-display);
    font-size: 19px;
    font-weight: 650;
    border-color: transparent;
    background: transparent;
    padding: 4px 6px;
    margin: 0 -6px;
  }
  .title-input:hover {
    border-color: var(--line);
  }
  .small {
    font-size: 12.5px;
    margin-top: -8px;
  }
  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .share-url {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px solid rgba(185, 247, 62, 0.35);
    background: rgba(185, 247, 62, 0.08);
    color: #d4fb8a;
    font-size: 12.5px;
    cursor: pointer;
    text-align: left;
  }
  .share-url span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fields {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 4px;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--dim);
    font-weight: 560;
  }
  .specs {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 12px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    font-size: 12.5px;
  }
  .specs div {
    display: flex;
    justify-content: space-between;
    gap: 10px;
  }
  .specs span {
    color: var(--dim);
  }
  .specs b {
    font-weight: 560;
    text-align: right;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
</style>
