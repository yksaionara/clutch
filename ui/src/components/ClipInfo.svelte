<script lang="ts">
  // Details panel of the clip viewer. Rendered once per clip (keyed by the viewer).
  import { api, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, dateTime, duration, kindLabel, timecode } from "../lib/format";
  import Icon from "./Icon.svelte";

  let { clip, onseek, onclose, onchange }: { clip: Clip; onseek: (sec: number) => void; onclose: () => void; onchange: (patch: Partial<Clip>) => void } = $props();
  // svelte-ignore state_referenced_locally
  let title = $state(clip.title), game = $state(clip.game), description = $state(clip.description), tags = $state(clip.tags.join(", "));

  async function save(patch: Partial<Clip>) {
    try {
      await api.patch(`/api/clips/${clip.id}`, patch);
      onchange(patch);
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }
  const tagList = () => tags.split(",").map((t) => t.trim()).filter(Boolean);
</script>

<aside>
  <div class="head"><h2>Details</h2><div class="spacer"></div><button class="btn ghost icon sm" onclick={onclose} aria-label="Hide details"><Icon name="x" /></button></div>
  <label>Title<input type="text" bind:value={title} onblur={() => title.trim() && title.trim() !== clip.title && save({ title: title.trim() })} onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()} /></label>
  <label>Game<input type="text" bind:value={game} onblur={() => game.trim() !== clip.game && save({ game: game.trim() })} /></label>
  <label>Tags<input type="text" bind:value={tags} placeholder="ace, ranked, funny" onblur={() => tagList().join() !== clip.tags.join() && save({ tags: tagList() })} /></label>
  <label>Description<textarea bind:value={description} rows="3" placeholder="What happened?" onblur={() => description !== clip.description && save({ description })}></textarea></label>

  {#if clip.bookmarks.length}
    <div class="section-title">Bookmarks</div>
    <div class="marks">{#each clip.bookmarks as b}<button class="chip" onclick={() => onseek(b / 1000)}><Icon name="bookmark" size={12} />{timecode(b / 1000)}</button>{/each}</div>
  {/if}

  <dl>
    <dt>Type</dt><dd>{kindLabel(clip.kind)}</dd>
    <dt>Captured</dt><dd>{dateTime(clip.created_at)}</dd>
    {#if clip.kind !== "screenshot"}<dt>Length</dt><dd>{duration(clip.duration_ms)}</dd>{/if}
    <dt>Resolution</dt><dd>{clip.width}×{clip.height}{clip.fps ? ` · ${Math.round(clip.fps)} fps` : ""}</dd>
    {#if clip.codec}<dt>Codec</dt><dd>{clip.codec.toUpperCase()}</dd>{/if}
    <dt>Size</dt><dd>{bytes(clip.size)}</dd>
    <dt>File</dt><dd class="selectable path">{clip.path}</dd>
  </dl>
</aside>

<style>
  aside { width: 320px; flex: none; display: flex; flex-direction: column; gap: 12px; padding: 14px 18px 18px; overflow-y: auto; background: var(--bg-2); border-left: 1px solid var(--line); }
  .head { display: flex; align-items: center; }
  label { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--dim); font-weight: 560; }
  .section-title { margin: 6px 0 -4px; }
  .marks { display: flex; flex-wrap: wrap; gap: 6px; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 7px 14px; margin: 6px 0 0; padding-top: 14px; border-top: 1px solid var(--line); font-size: 12.5px; }
  dt { color: var(--dim); }
  dd { margin: 0; text-align: right; min-width: 0; }
  .path { overflow-wrap: anywhere; color: var(--dim); }
</style>
