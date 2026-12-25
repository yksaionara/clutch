<script lang="ts">
  // Full-window clip viewer. It stays mounted while you move between clips, so fullscreen,
  // volume and speed carry over from one clip to the next.
  import { onDestroy, onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, mediaUrl, thumbUrl, type Clip } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { clipTitle, duration, dateTime } from "../lib/format";
  import { ms } from "../lib/motion";
  import Icon from "../components/Icon.svelte";
  import ClipInfo from "../components/ClipInfo.svelte";
  import MatchPanel from "../components/MatchPanel.svelte";
  import { eventText, markers, matchAt, resultText, type MatchReply } from "../lib/match";
  import ClipMixer from "../components/ClipMixer.svelte";

  const win = getCurrentWindow();
  const clip = $derived(store.openClip as Clip);
  const isShot = $derived(clip.kind === "screenshot");
  const isVideo = $derived(!isShot && clip.exists);
  const src = $derived(mediaUrl(clip));

  // ---------------------------------------------------------------- previous / next
  const list = $derived(store.libraryResults);
  const index = $derived(list.findIndex((c) => c.id === clip.id));
  const prev = $derived(index > 0 ? list[index - 1] : undefined);
  const next = $derived(index >= 0 ? list[index + 1] : undefined);
  function show(c: Clip | undefined) {
    if (!c || store.shareClip) return;
    const from = c === prev ? -60 : 60;
    store.openClip = c;
    frame?.animate([{ opacity: 0, transform: `translateX(${from}px)` }, {}], { duration: ms(380), easing: "cubic-bezier(0.22, 1, 0.36, 1)" });
  }

  // ---------------------------------------------------------------- player
  let frame = $state<HTMLElement>();
  let video = $state<HTMLVideoElement>();
  let paused = $state(true);
  let ended = $state(false);
  let time = $state(0);
  let length = $state(0);
  let buffered = $state(0);
  let failed = $state(false);
  let volume = $state(Number(localStorage.getItem("player.volume") ?? 1));
  let muted = $state(localStorage.getItem("player.muted") === "true");
  let loop = $state(localStorage.getItem("player.loop") === "true");
  let rate = $state(1);
  let mixing = $state(false);
  let previewing = $state(false);
  let info = $state(localStorage.getItem("player.info") === "true");
  let showMatch = $state(localStorage.getItem("player.match") === "true");
  let confirmDelete = $state(false);
  let hover = $state<number | null>(null);
  let scrubbing = $state(false);
  let resume = false;
  const total = $derived(length || clip.duration_ms / 1000);

  $effect(() => {
    localStorage.setItem("player.volume", String(volume));
    localStorage.setItem("player.muted", String(muted));
    localStorage.setItem("player.loop", String(loop));
    localStorage.setItem("player.info", String(info));
    localStorage.setItem("player.match", String(showMatch));
  });
  $effect(() => {
    if (!video) return;
    video.volume = volume;
    video.muted = muted || previewing;
    video.playbackRate = rate;
  });
  // A different clip: start clean.
  let shownId = "";
  $effect.pre(() => {
    if (clip.id === shownId) return;
    shownId = clip.id;
    time = length = buffered = 0;
    ended = failed = mixing = confirmDelete = false;
  });

  // ---------------------------------------------------------------- match details (VALORANT)
  let match = $state.raw<MatchReply | null>(null);
  let matchFor = "";
  let trackWidth = $state(0);
  const id = $derived(clip.id);
  $effect(() => {
    void store.matchTick;
    const want = id;
    if (matchFor !== want) match = null;
    matchFor = want;
    if (clip.game !== "VALORANT" || isShot) return;
    api.get<MatchReply>(`/api/clips/${want}/match`).then((r) => { if (matchFor === want) match = r; }).catch(() => {});
  });
  // A marker is 20 px wide.
  const marks = $derived(markers(match?.data?.events ?? [], trackWidth ? (total * 1000 * 21) / trackWidth : 0));
  const matchIndex = $derived(matchAt(match?.data?.matches ?? [], time * 1000));
  const played = $derived(match?.data?.matches[matchIndex]);
  const you = $derived(played?.players.find((p) => p.you));

  // Smooth progress while playing; no timers while paused.
  $effect(() => {
    if (paused || !video) return;
    let frame = 0;
    const step = () => {
      if (video && !scrubbing) time = video.currentTime;
      frame = requestAnimationFrame(step);
    };
    step();
    return () => cancelAnimationFrame(frame);
  });

  function toggle() {
    if (!video) return;
    wake();
    if (video.paused) video.play().catch(() => {});
    else video.pause();
  }
  function seek(sec: number) {
    if (!video) return;
    time = Math.max(0, Math.min(total, sec));
    video.currentTime = time;
    ended = false;
    wake();
  }
  function at(e: PointerEvent): number {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * total;
  }
  function scrubStart(e: PointerEvent) {
    if (!video || e.button) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    scrubbing = true;
    resume = !video.paused;
    video.pause();
    seek(at(e));
  }
  function scrubMove(e: PointerEvent) {
    hover = at(e);
    if (scrubbing) seek(hover);
  }
  function scrubEnd() {
    if (!scrubbing) return;
    scrubbing = false;
    if (resume) video?.play().catch(() => {});
  }
  function setVolume(v: number) {
    volume = Math.max(0, Math.min(1, v));
    muted = volume === 0;
    wake();
  }
  async function reloadMedia() {
    // The file changed on disk: fetch its new size (part of the media address), keep the place.
    const keep = video?.currentTime ?? 0, playing = !video?.paused;
    const fresh = await api.get<Clip>(`/api/clips/${clip.id}`);
    if (fresh.id !== clip.id) return;
    store.openClip = fresh;
    video?.addEventListener("loadedmetadata", () => {
      seek(keep);
      if (playing) video?.play().catch(() => {});
    }, { once: true });
  }

  // Controls fade out while watching.
  let idle = $state(false);
  let idleTimer: number | undefined;
  function wake() {
    idle = false;
    clearTimeout(idleTimer);
    idleTimer = window.setTimeout(() => (idle = true), 2200);
  }
  const hidden = $derived(idle && !paused && !mixing && isVideo);

  // ---------------------------------------------------------------- fullscreen
  let full = $state(false);
  async function setFull(on: boolean) {
    full = on;
    await win.setFullscreen(on).catch(() => {});
  }

  // One click plays/pauses, a double click toggles fullscreen without the pause flicker.
  let clickTimer: number | undefined;
  function click() {
    clearTimeout(clickTimer);
    if (mixing) return void (mixing = false);
    clickTimer = window.setTimeout(toggle, 180);
  }
  function dblclick() {
    clearTimeout(clickTimer);
    setFull(!full);
  }

  function onKey(e: KeyboardEvent) {
    if (store.shareClip || e.altKey || e.ctrlKey || e.metaKey) return;
    const t = e.target as HTMLElement;
    if (e.key === "Escape") {
      if (t.matches("input,textarea")) return t.blur();
      if (mixing) mixing = false;
      else if (full) setFull(false);
      else close();
      return;
    }
    if (t.matches("input,textarea,select,[contenteditable]")) return;
    const k = e.key.toLowerCase();
    const map: Record<string, () => void> = {
      arrowleft: () => show(prev),
      arrowright: () => show(next),
      " ": toggle,
      k: toggle,
      j: () => seek(time - 5),
      l: () => seek(time + 5),
      ",": () => (video?.pause(), seek(time - 1 / (clip.fps || 60))),
      ".": () => (video?.pause(), seek(time + 1 / (clip.fps || 60))),
      arrowup: () => setVolume(volume + 0.05),
      arrowdown: () => setVolume(volume - 0.05),
      m: () => (muted = !muted),
      f: () => setFull(!full),
    };
    if (map[k]) {
      e.preventDefault();
      map[k]();
    }
  }

  // ---------------------------------------------------------------- actions
  function close() {
    store.closeClip();
  }
  function changed(patch: Partial<Clip>) {
    if (store.openClip) store.openClip = { ...store.openClip, ...patch };
  }
  async function run(work: () => Promise<unknown>, msg?: string) {
    try {
      await work();
      if (msg) store.toast(msg, "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }
  const fav = () => run(async () => {
    const favorite = !clip.favorite;
    await api.patch(`/api/clips/${clip.id}`, { favorite });
    changed({ favorite });
  });
  const del = () => run(async () => {
    const id = clip.id, after = next ?? prev;
    await api.del(`/api/clips/${id}`);
    store.libraryResults = list.filter((c) => c.id !== id);
    if (after) store.openClip = after;
    else close();
  }, "Moved to the Recycle Bin");

  onMount(() => {
    wake();
    // Opened from outside the library (Record page, a link): browse everything, newest first.
    if (index < 0) api.get<Clip[]>("/api/clips?sort=newest&limit=5000").then((l) => (store.libraryResults = l)).catch(() => {});
  });
  onDestroy(() => {
    clearTimeout(idleTimer);
    clearTimeout(clickTimer);
    if (full) win.setFullscreen(false).catch(() => {});
    if (video) {
      // Release the decoder and its frames right away.
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
  });
</script>

<svelte:window onkeydown={onKey} />

<div class="viewer" class:full class:hidden role="dialog" aria-label="Clip viewer" tabindex="-1" onpointermove={wake}>
  <div class="main">
    <header>
      <button class="tool" onclick={close} title="Back (Esc)" aria-label="Close"><Icon name="arrowLeft" size={18} /></button>
      <div class="what">
        <b title={clip.title}>{clipTitle(clip)}</b>
        <span>{clip.game || "Clip"} · {dateTime(clip.created_at)}{#if index >= 0 && list.length > 1}{" · "}{(index + 1).toLocaleString()} of {list.length.toLocaleString()}{/if}</span>
      </div>
      <div class="spacer"></div>
      {#if match && match.state !== "none"}
        <button class="matchbtn" class:lit={showMatch && !full} onclick={() => { showMatch = !showMatch; if (showMatch) info = false; }} title="Match details">
          <Icon name="skull" size={15} />
          {#if played && you}<b class="tabular">{you.kills} / {you.deaths} / {you.assists}</b>{#if resultText(played)}<span class={played.result}>{resultText(played)}</span>{/if}
          {:else if match.state === "off"}Show kills{:else}Match{/if}
        </button>
      {/if}
      {#if clip.exists}
        {#if !isShot}<button class="btn sm" title="Edit" onclick={() => store.openEditor(clip)}><Icon name="scissors" />Edit</button><button class="btn sm" title="Make a vertical version for TikTok or Shorts" onclick={() => store.openEditor(clip, true)}><Icon name="vertical" />TikTok</button>{/if}
        <button class="btn sm primary" title={clip.share_url ? "Copy Link" : "Create Link"} onclick={() => (clip.share_url ? run(() => api.post("/api/clipboard", { text: clip.share_url }), "Link copied") : store.openShare(clip, "link"))}><Icon name="link" />{clip.share_url ? "Copy Link" : "Create Link"}</button>
        <span class="sep"></span>
        <button class="tool" title="Copy file (paste it into Discord)" onclick={() => run(() => api.post(`/api/clips/${clip.id}/copy-file`), "File copied. Paste it into Discord or anywhere.")}><Icon name="copy" size={17} /></button>
        <button class="tool" title="Send to phone" onclick={() => store.openShare(clip, "phone")}><Icon name="phone" size={17} /></button>
        <button class="tool" title="Show in folder" onclick={() => run(() => api.post(`/api/clips/${clip.id}/reveal`))}><Icon name="folder" size={17} /></button>
      {/if}
      <button class="tool" class:faved={clip.favorite} title="Favorite" onclick={fav}><Icon name={clip.favorite ? "starFill" : "star"} size={17} /></button>
      {#if confirmDelete}
        <button class="btn sm danger" onclick={del} onblur={() => (confirmDelete = false)}>Delete?</button>
      {:else}
        <button class="tool" title="Delete" onclick={() => (confirmDelete = true)}><Icon name="trash" size={17} /></button>
      {/if}
      <button class="tool" class:lit={info} title="Details" onclick={() => { info = !info; if (info) showMatch = false; }}><Icon name="info" size={17} /></button>
    </header>

    <div class="stage">
      <button class="arrow left" disabled={!prev} onclick={() => show(prev)} title="Previous clip (←)" aria-label="Previous clip"><Icon name="chevronLeft" size={38} /></button>
      <div class="frame" bind:this={frame}>
        {#if !clip.exists}
          <div class="note"><Icon name="alert" size={28} /><p>The file for this clip was moved or deleted.</p><code class="selectable">{clip.path}</code></div>
        {:else if isShot}
          <img src={src} alt={clip.title} />
        {:else}
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            bind:this={video}
            {src}
            poster={thumbUrl(clip.id)}
            {loop}
            autoplay
            playsinline
            preload="auto"
            onclick={click}
            ondblclick={dblclick}
            onplay={() => ((paused = false), (ended = false), wake())}
            onpause={() => (paused = true)}
            onended={() => (ended = true)}
            onerror={() => (failed = !!video?.getAttribute("src"))}
            onloadedmetadata={() => { length = video!.duration; video!.playbackRate = rate; }}
            ontimeupdate={() => { if (!scrubbing) time = video!.currentTime; }}
            onprogress={() => { const b = video!.buffered; buffered = b.length ? b.end(b.length - 1) : 0; }}
          ></video>
          {#if failed}<div class="note over"><Icon name="alert" size={28} /><p>This clip can't be played here.</p><button class="btn" onclick={() => run(() => api.post(`/api/clips/${clip.id}/open`))}>Open in your video player</button></div>
          {:else if paused && !scrubbing && time > 0.05}<button class="big" onclick={toggle} aria-label={ended ? "Replay" : "Play"}><Icon name={ended ? "refresh" : "play"} size={34} /></button>{/if}
          {#if mixing && video}
            <div class="mixpop">{#key clip.id}<ClipMixer {clip} {video} volume={muted ? 0 : volume} onpreview={(on) => (previewing = on)} onsaved={reloadMedia} />{/key}</div>
          {/if}
          <div class="controls">
            <div class="track" bind:clientWidth={trackWidth} role="slider" tabindex="-1" aria-label="Position" aria-valuemin="0" aria-valuemax={total} aria-valuenow={time} onpointerdown={scrubStart} onpointermove={scrubMove} onpointerup={scrubEnd} onpointercancel={scrubEnd} onpointerleave={() => (hover = null)}>
              <div class="line">
                <div class="buf" style="width:{total ? (buffered / total) * 100 : 0}%"></div>
                <div class="pos" style="width:{total ? (time / total) * 100 : 0}%"></div>
                {#each clip.bookmarks as b}<i style="left:{(b / 1000 / total) * 100}%"></i>{/each}
              </div>
              {#each marks as m}
                <button class="mark {m.kind}" tabindex="-1" style="left:{(m.t / 1000 / total) * 100}%" aria-label={m.events.map(eventText).join(", ")}
                  onpointerdown={(e) => e.stopPropagation()} onpointermove={(e) => { e.stopPropagation(); hover = null; }} onclick={() => seek(m.t / 1000 - 2)}>
                  {#if m.kind !== "assist"}<Icon name="skull" size={14} />{/if}{#if m.events.length > 1}<sup>{m.events.length}</sup>{/if}
                  <span class="marktip" class:start={m.t / 1000 / total < 0.15} class:end={m.t / 1000 / total > 0.85}>{#each m.events.slice(0, 6) as e}<span>{eventText(e)}</span>{/each}{#if m.events.length > 6}<span>and {m.events.length - 6} more</span>{/if}</span>
                </button>
              {/each}
              {#if hover !== null}<span class="tip tabular" style="left:{(hover / total) * 100}%">{duration(hover * 1000)}</span>{/if}
            </div>
            <div class="bar">
              <button class="ctl" onclick={toggle} title="Play / pause (Space)"><Icon name={paused ? "play" : "pause"} size={20} /></button>
              <span class="tabular clock">{duration(Math.floor(time) * 1000)} <em>/ {duration(total * 1000)}</em></span>
              <div class="vol">
                <button class="ctl" onclick={() => (muted = !muted)} title="Mute (M)"><Icon name={muted || !volume ? "volumeX" : "volume"} size={20} /></button>
                <input class="slider" type="range" min="0" max="1" step="0.01" value={muted ? 0 : volume} aria-label="Volume" style="--pct:{(muted ? 0 : volume) * 100}%" oninput={(e) => setVolume(Number(e.currentTarget.value))} />
              </div>
              <div class="spacer"></div>
              {#if clip.tracks.length > 1}<button class="ctl text" class:lit={mixing} onclick={() => (mixing = !mixing)} title="Change how loud the game, voice chat and your mic are in this clip"><Icon name="sliders" size={19} />Audio</button>{/if}
              <select class="speed" bind:value={rate} title="Speed" aria-label="Speed">{#each [0.25, 0.5, 0.75, 1, 1.5, 2] as r}<option value={r}>{r}x</option>{/each}</select>
              <button class="ctl" class:lit={loop} onclick={() => (loop = !loop)} title="Loop"><Icon name="repeat" size={18} /></button>
              <button class="ctl" onclick={() => setFull(!full)} title="Fullscreen (F)"><Icon name={full ? "shrink" : "expand"} size={19} /></button>
            </div>
          </div>
        {/if}
      </div>
      <button class="arrow right" disabled={!next} onclick={() => show(next)} title="Next clip (→)" aria-label="Next clip"><Icon name="chevronRight" size={38} /></button>
    </div>
  </div>
  {#if showMatch && !full && match && match.state !== "none"}
    <MatchPanel reply={match} current={matchIndex} onseek={seek} onclose={() => (showMatch = false)} />
  {:else if info && !full}
    {#key clip.id}<ClipInfo {clip} onseek={seek} onclose={() => (info = false)} onchange={changed} />{/key}
  {/if}
</div>

<style>
  .viewer { position: fixed; inset: var(--titlebar) 0 0; z-index: 40; display: flex; background: var(--bg); outline: none; }
  .main { flex: 1; min-width: 0; display: flex; flex-direction: column; container-type: inline-size; }
  header { display: flex; align-items: center; gap: 6px; height: 58px; flex: none; padding: 0 20px 0 16px; }
  .what { min-width: 0; display: flex; flex-direction: column; margin-left: 6px; line-height: 1.3; }
  .what b { font-weight: 650; }
  .what b, .what span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what span { font-size: 12px; color: var(--dim); }
  .sep { width: 1px; height: 20px; background: var(--line-2); margin: 0 4px; }
  .tool { display: grid; place-items: center; flex: none; width: 34px; height: 34px; border: 0; border-radius: 10px; background: transparent; color: var(--text-2); cursor: pointer; transition: background var(--t), color var(--t), transform 420ms var(--spring); }
  .tool:hover { background: var(--raise); color: var(--text); }
  .tool:active { transform: scale(0.88); }
  .lit { color: var(--accent-text) !important; }
  .controls .lit { color: var(--accent) !important; }
  .faved { color: var(--star); }

  .stage { flex: 1; min-height: 0; display: flex; align-items: center; padding-bottom: 18px; }
  .arrow { align-self: stretch; flex: none; width: 58px; display: grid; place-items: center; border: 0; background: transparent; color: var(--text); opacity: 0.6; cursor: pointer; transition: opacity var(--t); }
  .arrow :global(.icon) { transition: transform 460ms var(--spring); }
  .arrow.left:active :global(.icon) { transform: translateX(-6px); }
  .arrow.right:active :global(.icon) { transform: translateX(6px); }
  .arrow:hover:not(:disabled) { opacity: 1; }
  .arrow:hover:not(:disabled) :global(.icon) { transform: scale(1.12); }
  .arrow :global(svg) { stroke-width: 1.6; }
  .arrow:disabled { opacity: 0.15; cursor: default; }
  .frame { position: relative; flex: 1; min-width: 0; height: 100%; display: grid; place-items: center; overflow: hidden; border-radius: 18px; background: #000; color: #fff; box-shadow: 0 0 0 1px var(--line); view-transition-name: clip; }
  video, img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: contain; }
  .note { display: flex; flex-direction: column; align-items: center; gap: 10px; color: var(--dim); padding: 40px; text-align: center; }
  .note.over { position: absolute; inset: 0; justify-content: center; background: rgba(0, 0, 0, 0.85); }
  .big { position: absolute; display: grid; place-items: center; width: 78px; height: 78px; border: 0; border-radius: 50%; background: rgba(0, 0, 0, 0.6); color: #fff; cursor: pointer; animation: bigin 420ms var(--spring); transition: transform 420ms var(--spring); }
  @keyframes bigin { from { opacity: 0; transform: scale(0.6); } }
  .big:hover { transform: scale(1.08); }
  .big:hover { background: rgba(0, 0, 0, 0.8); }

  .controls { position: absolute; left: 0; right: 0; bottom: 0; padding-top: 46px; background: linear-gradient(transparent, rgba(0, 0, 0, 0.82)); pointer-events: none; transition: opacity 320ms var(--ease), transform 420ms var(--ease); }
  .controls > * { pointer-events: auto; }
  .track { position: relative; height: 16px; display: flex; align-items: flex-end; cursor: pointer; touch-action: none; outline: none; }
  .line { position: relative; width: 100%; height: 3px; background: rgba(255, 255, 255, 0.22); transition: height 100ms; }
  .track:hover .line { height: 6px; }
  .line div { position: absolute; left: 0; top: 0; bottom: 0; }
  .buf { background: rgba(255, 255, 255, 0.25); }
  .pos { background: var(--accent); }
  .line i { position: absolute; top: -2px; bottom: -2px; width: 3px; margin-left: -1px; background: #fff; border-radius: 2px; }
  .tip { position: absolute; bottom: 18px; transform: translateX(-50%); padding: 2px 7px; border-radius: 5px; background: rgba(0, 0, 0, 0.85); font-size: 12px; pointer-events: none; }
  .mark { position: absolute; bottom: 9px; display: grid; place-items: center; width: 20px; height: 20px; padding: 0; margin-left: -10px; border: 0; border-radius: 6px; background: var(--accent); color: #0a0a0a; cursor: pointer; }
  .mark::after { content: ""; position: absolute; top: 100%; left: 50%; width: 2px; height: 6px; margin-left: -1px; background: inherit; }
  .mark.death { background: #ff5c74; }
  .mark.assist { width: 8px; height: 8px; margin-left: -4px; bottom: 11px; border-radius: 50%; background: #fff; }
  .mark.assist::before { content: ""; position: absolute; inset: -6px; }
  .mark.assist::after { display: none; }
  .mark:hover { z-index: 1; filter: brightness(1.15); }
  .mark sup { position: absolute; top: -7px; right: -6px; min-width: 14px; padding: 0 3px; border-radius: 7px; background: #fff; color: #0a0a0a; font-size: 10px; font-weight: 700; line-height: 14px; }
  .marktip { display: none; position: absolute; bottom: 28px; left: 50%; transform: translateX(-50%); flex-direction: column; gap: 2px; padding: 5px 9px; border-radius: 6px; background: rgba(0, 0, 0, 0.9); color: #fff; font-size: 12px; white-space: nowrap; pointer-events: none; }
  .marktip.start { left: 0; transform: none; }
  .marktip.end { left: auto; right: 0; transform: none; }
  .mark:hover .marktip { display: flex; }
  .matchbtn { display: flex; align-items: center; gap: 8px; flex: none; height: 32px; padding: 0 11px; margin-right: 4px; border: 0; border-radius: 8px; background: var(--raise); color: var(--text); font: inherit; font-size: 13px; font-weight: 600; white-space: nowrap; cursor: pointer; }
  .matchbtn:hover { background: var(--raise-2); }
  .matchbtn :global(.icon) { color: var(--accent); }
  .matchbtn .won { color: var(--ok-text); }
  .matchbtn .lost { color: var(--danger-text); }
  .bar { display: flex; align-items: center; gap: 4px; height: 50px; padding: 0 12px; }
  .ctl { display: grid; place-items: center; min-width: 36px; height: 36px; border: 0; border-radius: 8px; background: transparent; color: #fff; cursor: pointer; }
  .ctl.text { display: flex; align-items: center; gap: 7px; padding: 0 10px; font-weight: 600; font-size: 13px; }
  .ctl:hover { background: rgba(255, 255, 255, 0.14); }
  .clock { font-size: 13px; font-weight: 600; margin: 0 6px; white-space: nowrap; }
  .clock em { font-style: normal; font-weight: 500; color: rgba(255, 255, 255, 0.65); }
  .vol { display: flex; align-items: center; }
  .vol .slider { width: 0; opacity: 0; transition: width 140ms, opacity 140ms; }
  .vol:hover .slider, .vol:focus-within .slider { width: 84px; opacity: 1; margin: 0 8px; }
  .speed { width: 66px; height: 34px; border: 0; background-color: transparent; font-size: 13px; font-weight: 600; padding: 0 22px 0 8px; background-position: right 6px center; cursor: pointer; }
  .speed option { color: var(--text); }
  .mixpop { position: absolute; right: 14px; bottom: 76px; z-index: 2; }

  .full { inset: 0; z-index: 80; }
  .full header { position: absolute; left: 0; right: 0; top: 0; z-index: 3; background: linear-gradient(rgba(0, 0, 0, 0.8), transparent); transition: opacity 320ms var(--ease), transform 420ms var(--ease); }
  .full .stage { padding: 0; }
  .full .frame { border-radius: 0; box-shadow: none; }
  .full .arrow { position: absolute; top: 80px; bottom: 80px; z-index: 3; transition: opacity 320ms var(--ease), transform 420ms var(--ease); }
  .full .left { left: 0; }
  .full .right { right: 0; }
  .hidden .controls, .full.hidden header, .full.hidden .arrow { opacity: 0; }
  .hidden .frame, .full.hidden { cursor: none; }
  /* Little room (small window, or the details drawer is open): icons only. */
  @container (max-width: 720px) { header { gap: 2px; } header .btn:not(.danger) { font-size: 0; gap: 0; padding: 0 10px; } header .sep { display: none; } .matchbtn { padding: 0 9px; margin: 0; } .matchbtn span:not(:global(.icon)) { display: none; } }
  @media (max-width: 900px) { .arrow { width: 40px; } header .btn { padding: 0 9px; } }
</style>
