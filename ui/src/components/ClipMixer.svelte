<script lang="ts">
  // Per-track volume for a saved clip. Plays the separate tracks in place of the clip's mixed
  // audio so every change is heard at once, then rebuilds the mix in the file on "Save".
  import { onDestroy } from "svelte";
  import { absUrl, api, type Clip, type Stem } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let { clip, video, volume, onpreview, onsaved }: { clip: Clip; video: HTMLVideoElement; volume: number; onpreview: (on: boolean) => void; onsaved: () => Promise<void> } = $props();

  interface Channel { stem: Stem; volume: number; el: HTMLAudioElement; gain: GainNode }
  let channels = $state.raw<Channel[]>([]);
  let volumes = $state<number[]>([]);
  let saved = $state<number[]>([]);
  let error = $state("");
  let saving = $state(false);
  let ctx: AudioContext | undefined;
  let master: GainNode | undefined;
  let timer: number | undefined;
  let gone = false;
  const dirty = $derived(volumes.some((v, i) => v !== saved[i]));

  // svelte-ignore state_referenced_locally
  const id = clip.id, player = video;

  (async () => {
    try {
      const r = await api.get<{ stems: Stem[]; volumes: number[] | null }>(`/api/clips/${id}/stems`);
      if (gone) return;
      if (!r.stems.length) throw new Error("This clip has no separate audio tracks.");
      ctx = new AudioContext();
      master = ctx.createGain();
      // Same job as the limiter used when saving: catch peaks when tracks are turned up.
      const limit = new DynamicsCompressorNode(ctx, { threshold: -2, knee: 0, ratio: 20, attack: 0.002, release: 0.08 });
      master.connect(limit).connect(ctx.destination);
      saved = r.stems.map((_, i) => r.volumes?.[i] ?? 1);
      volumes = [...saved];
      channels = r.stems.map((stem) => {
        const el = new Audio();
        el.crossOrigin = "anonymous";
        el.preload = "auto";
        el.src = absUrl(stem.url);
        const gain = ctx!.createGain();
        ctx!.createMediaElementSource(el).connect(gain).connect(master!);
        return { stem, volume: 1, el, gain };
      });
      onpreview(true);
      timer = window.setInterval(sync, 120);
      sync();
    } catch (e) {
      if (!gone) error = String((e as Error).message);
    }
  })();

  function sync() {
    for (const c of channels) {
      if (c.el.playbackRate !== player.playbackRate) c.el.playbackRate = player.playbackRate;
      if (Math.abs(c.el.currentTime - player.currentTime) > 0.09) c.el.currentTime = player.currentTime;
      if (player.paused || player.seeking || player.ended) c.el.pause();
      else if (c.el.paused) c.el.play().catch(() => {});
    }
  }
  $effect(() => {
    channels.forEach((c, i) => (c.gain.gain.value = volumes[i]));
    if (master) master.gain.value = volume;
  });

  function release() {
    clearInterval(timer);
    for (const c of channels) {
      c.el.pause();
      c.el.removeAttribute("src");
      c.el.load();
    }
    channels = [];
    void ctx?.close();
    ctx = undefined;
  }
  onDestroy(() => {
    gone = true;
    release();
    onpreview(false);
  });

  async function save() {
    saving = true;
    try {
      await api.post(`/api/clips/${id}/mix`, { volumes });
      saved = [...volumes];
      store.toast("Clip audio updated", "ok");
      if (!gone) await onsaved();
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    saving = false;
  }
  const icon = (t: string) => (/mic/i.test(t) ? "mic" : /voice/i.test(t) ? "users" : /game/i.test(t) ? "gamepad" : "music") as "mic" | "users" | "gamepad" | "music";
</script>

<div class="mix" role="group" aria-label="Clip audio levels">
  <div class="head"><b>Clip audio</b><div class="spacer"></div><button class="link" disabled={volumes.every((v) => v === 1)} onclick={() => (volumes = volumes.map(() => 1))}>Reset</button></div>
  {#if error}
    <p class="muted">{error}</p>
  {:else if !channels.length}
    <p class="muted">Loading tracks…</p>
  {:else}
    {#each channels as c, i (c.stem.index)}
      <div class="ch">
        <button title={volumes[i] ? "Mute" : "Unmute"} class:off={!volumes[i]} onclick={() => (volumes[i] = volumes[i] ? 0 : 1)}><Icon name={volumes[i] ? icon(c.stem.title) : "volumeX"} size={16} /></button>
        <span class="nm">{c.stem.title}</span>
        <input class="slider" type="range" min="0" max="2" step="0.01" value={volumes[i]} aria-label="{c.stem.title} volume" style="--pct:{volumes[i] * 50}%" oninput={(e) => { const v = Number(e.currentTarget.value); volumes[i] = Math.abs(v - 1) < 0.03 ? 1 : v; }} ondblclick={() => (volumes[i] = 1)} />
        <span class="tabular pct">{Math.round(volumes[i] * 100)}%</span>
      </div>
    {/each}
    <button class="btn primary sm" disabled={!dirty || saving} onclick={save}>{saving ? "Saving…" : dirty ? "Save to clip" : "Saved"}</button>
  {/if}
</div>

<style>
  .mix { width: 340px; padding: 14px 16px 16px; border-radius: 10px; background: var(--panel); border: 1px solid var(--line-2); box-shadow: var(--shadow); display: flex; flex-direction: column; gap: 10px; }
  .head { display: flex; align-items: center; }
  .link { border: 0; background: none; color: var(--text-2); cursor: pointer; font-size: 12.5px; }
  .link:disabled { opacity: 0.4; cursor: default; }
  .ch { display: flex; align-items: center; gap: 10px; }
  .ch button { display: grid; place-items: center; width: 26px; height: 26px; border: 0; border-radius: 6px; background: transparent; cursor: pointer; }
  .ch button:hover { background: var(--raise); }
  .ch button.off { color: var(--danger-text); }
  .nm { width: 82px; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .slider { flex: 1; min-width: 0; }
  .pct { width: 38px; text-align: right; font-size: 12px; }
  p { margin: 4px 0; font-size: 13px; }
</style>
