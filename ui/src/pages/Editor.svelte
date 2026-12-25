<script lang="ts">
  import { onMount, onDestroy, untrack } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, mediaUrl, absUrl, type Stem, type Clip, type Job } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { clipTitle, timecode, duration as fmtDur } from "../lib/format";
  import Icon from "../components/Icon.svelte";
  import Toggle from "../components/Toggle.svelte";

  interface Seg { start: number; end: number; speed: number }
  interface Txt { id: string; text: string; x: number; y: number; size: number; color: string; background: boolean; bold: boolean; start: number | null; end: number | null }
  interface Track { index: number; title: string; volume: number; muted: boolean }
  interface Edit {
    segments: Seg[];
    crop: { x: number; y: number; w: number; h: number } | null;
    rotate: number;
    canvas: string;
    fit: string;
    fg_scale: number;
    fg_y: number;
    texts: Txt[];
    image: { path: string; x: number; y: number; w: number } | null;
    tracks: Track[];
  }

  const clip = $state<Clip | null>(store.editorClip);
  let video: HTMLVideoElement | undefined = $state();
  let canvas: HTMLCanvasElement | undefined = $state();
  let stage: HTMLDivElement | undefined = $state();
  let bar: HTMLDivElement | undefined = $state();
  let dur = $state(0);
  let t = $state(0);
  let playing = $state(false);
  let tab = $state<"layout" | "text" | "audio" | "export">(store.editorVertical ? "layout" : "layout");
  let cropping = $state(false);
  let selText = $state<string | null>(null);
  let selSeg = $state(0);
  let srcW = $state(1920);
  let srcH = $state(1080);
  let stems: Stem[] = $state([]);
  let audioCtx: AudioContext | null = null;
  let stemEls: { el: HTMLAudioElement; gain: GainNode; index: number }[] = [];
  let raf = 0;
  let exportJob = $state<string | null>(null);
  let fmt = $state({ preset: store.editorVertical ? "tiktok" : "source", codec: "h264", quality: "high", fps: 0, height: 0, title: "" });

  let ed = $state<Edit>({
    segments: [],
    crop: null,
    rotate: 0,
    canvas: store.editorVertical ? "9:16" : "source",
    fit: "blur",
    fg_scale: 1,
    fg_y: 0.5,
    texts: [],
    image: null,
    tracks: [],
  });
  let past: string[] = $state([]);
  let future: string[] = $state([]);

  function snapshot() {
    past.push(JSON.stringify(ed));
    if (past.length > 100) past.shift();
    future = [];
  }
  function undo() {
    const p = past.pop();
    if (!p) return;
    future.push(JSON.stringify(ed));
    ed = JSON.parse(p);
    draw();
  }
  function redo() {
    const f = future.pop();
    if (!f) return;
    past.push(JSON.stringify(ed));
    ed = JSON.parse(f);
    draw();
  }
  /** Applies a change with an undo step. */
  function commit(fn: () => void) {
    snapshot();
    fn();
    draw();
  }

  const outDuration = $derived(ed.segments.reduce((a, s) => a + (s.end - s.start) / s.speed, 0));
  const job = $derived(store.jobs.find((j: Job) => j.id === exportJob));

  function segAt(time: number) {
    return ed.segments.findIndex((s) => time >= s.start - 1e-3 && time <= s.end + 1e-3);
  }
  function outTime(time: number) {
    let acc = 0;
    for (const s of ed.segments) {
      if (time >= s.end) acc += (s.end - s.start) / s.speed;
      else if (time >= s.start) return acc + (time - s.start) / s.speed;
    }
    return acc;
  }

  async function init() {
    if (!clip || !video) return;
    await new Promise<void>((res) => {
      if (video!.readyState >= 1) return res();
      video!.addEventListener("loadedmetadata", () => res(), { once: true });
    });
    dur = video.duration || clip.duration_ms / 1000;
    srcW = video.videoWidth || clip.width;
    srcH = video.videoHeight || clip.height;
    ed.segments = [{ start: 0, end: dur, speed: 1 }];
    // Separate audio tracks (stems) let the editor rebalance Game / Voice / Mic.
    if (clip.tracks.length > 1) {
      try {
        stems = (await api.get<{ stems: Stem[] }>(`/api/clips/${clip.id}/stems`)).stems;
      } catch {
        stems = [];
      }
    }
    if (stems.length) {
      ed.tracks = stems.map((s) => ({ index: s.index, title: s.title, volume: 1, muted: false }));
      setupStems();
    } else {
      ed.tracks = [{ index: 0, title: "Audio", volume: 1, muted: false }];
    }
    fmt.title = clip.title + (store.editorVertical ? " vertical" : " edit");
    draw();
  }

  function setupStems() {
    if (!video) return;
    audioCtx = new AudioContext();
    video.muted = true;
    stemEls = stems.map((s) => {
      const el = new Audio();
      el.crossOrigin = "anonymous";
      el.src = absUrl(s.url);
      el.preload = "auto";
      const node = audioCtx!.createMediaElementSource(el);
      const gain = audioCtx!.createGain();
      node.connect(gain).connect(audioCtx!.destination);
      return { el, gain, index: s.index };
    });
    applyGains();
  }

  function applyGains() {
    for (const s of stemEls) {
      const tr = ed.tracks.find((x) => x.index === s.index);
      s.gain.gain.value = tr && !tr.muted ? tr.volume : 0;
    }
    if (!stemEls.length && video) {
      const tr = ed.tracks[0];
      video.muted = !!tr?.muted;
      video.volume = Math.min(1, tr?.volume ?? 1);
    }
  }

  function syncStems(force = false) {
    if (!video) return;
    for (const s of stemEls) {
      s.el.playbackRate = video.playbackRate;
      if (force || Math.abs(s.el.currentTime - video.currentTime) > 0.08) s.el.currentTime = video.currentTime;
      if (!video.paused && s.el.paused) s.el.play().catch(() => {});
      if (video.paused && !s.el.paused) s.el.pause();
    }
  }

  function loop() {
    if (!video) return;
    t = video.currentTime;
    const i = segAt(t);
    if (!video.paused) {
      if (i < 0) {
        const next = ed.segments.find((s) => s.start > t);
        if (next) seek(next.start, true);
        else stop();
      } else {
        const s = ed.segments[i];
        if (video.playbackRate !== s.speed) video.playbackRate = s.speed;
        if (t >= s.end - 0.02) {
          const next = ed.segments[i + 1];
          if (next) seek(next.start, true);
          else stop();
        }
      }
      syncStems();
    }
    draw();
    if (!video.paused) raf = requestAnimationFrame(loop);
  }

  function play() {
    if (!video) return;
    if (audioCtx?.state === "suspended") audioCtx.resume();
    const last = ed.segments[ed.segments.length - 1];
    if (segAt(video.currentTime) < 0 || (last && video.currentTime >= last.end - 0.05)) video.currentTime = ed.segments[0]?.start ?? 0;
    video.play();
    playing = true;
    syncStems(true);
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(loop);
  }
  function stop() {
    video?.pause();
    playing = false;
    syncStems(true);
    draw();
  }
  function toggle() {
    playing ? stop() : play();
  }
  function seek(time: number, keepPlaying = false) {
    if (!video) return;
    video.currentTime = Math.max(0, Math.min(dur, time));
    t = video.currentTime;
    if (!keepPlaying) syncStems(true);
    else for (const s of stemEls) s.el.currentTime = video.currentTime;
    const i = segAt(t);
    if (i >= 0) selSeg = i;
    video.addEventListener("seeked", () => draw(), { once: true });
  }

  // ---------------------------------------------------------------- preview rendering
  const frame = document.createElement("canvas");

  function canvasSize(): [number, number] {
    const rot = ed.rotate % 180 !== 0;
    const cw = (ed.crop ? ed.crop.w : 1) * srcW;
    const ch = (ed.crop ? ed.crop.h : 1) * srcH;
    const [w, h] = rot ? [ch, cw] : [cw, ch];
    const ratios: Record<string, number> = { "9:16": 9 / 16, "16:9": 16 / 9, "1:1": 1, "4:5": 4 / 5 };
    const r = ratios[ed.canvas];
    const maxSide = 960;
    if (!r) {
      const k = maxSide / Math.max(w, h);
      return [Math.round(w * k), Math.round(h * k)];
    }
    return r < 1 ? [Math.round(maxSide * r), maxSide] : [maxSide, Math.round(maxSide / r)];
  }

  function draw() {
    if (!canvas || !video || video.readyState < 2) return;
    const ctx = canvas.getContext("2d")!;
    if (cropping) {
      // Show the full source frame while choosing the crop.
      const k = 960 / Math.max(srcW, srcH);
      canvas.width = Math.round(srcW * k);
      canvas.height = Math.round(srcH * k);
      ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
      return;
    }
    const [W, H] = canvasSize();
    if (canvas.width !== W || canvas.height !== H) {
      canvas.width = W;
      canvas.height = H;
    }
    // 1) Crop + rotate into an intermediate frame.
    const c = ed.crop ?? { x: 0, y: 0, w: 1, h: 1 };
    const sx = c.x * srcW, sy = c.y * srcH, sw = c.w * srcW, sh = c.h * srcH;
    const rot = ((ed.rotate % 360) + 360) % 360;
    const fw = rot % 180 ? sh : sw;
    const fh = rot % 180 ? sw : sh;
    const scale = Math.min(1, 1280 / Math.max(fw, fh));
    frame.width = Math.round(fw * scale);
    frame.height = Math.round(fh * scale);
    const f = frame.getContext("2d")!;
    f.save();
    f.translate(frame.width / 2, frame.height / 2);
    f.rotate((rot * Math.PI) / 180);
    const dw = sw * scale, dh = sh * scale;
    f.drawImage(video, sx, sy, sw, sh, -dw / 2, -dh / 2, dw, dh);
    f.restore();
    // 2) Compose on the canvas.
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, W, H);
    if (ed.canvas === "source") {
      ctx.drawImage(frame, 0, 0, W, H);
    } else if (ed.fit === "fill") {
      const k = Math.max(W / frame.width, H / frame.height);
      ctx.drawImage(frame, (W - frame.width * k) / 2, (H - frame.height * k) / 2, frame.width * k, frame.height * k);
    } else {
      if (ed.fit === "blur") {
        const k = Math.max(W / frame.width, H / frame.height);
        ctx.filter = "blur(18px) brightness(0.88) saturate(1.15)";
        ctx.drawImage(frame, (W - frame.width * k) / 2 - 20, (H - frame.height * k) / 2 - 20, frame.width * k + 40, frame.height * k + 40);
        ctx.filter = "none";
      }
      const w = W * ed.fg_scale;
      const h = (frame.height / frame.width) * w;
      ctx.drawImage(frame, (W - w) / 2, (H - h) * ed.fg_y, w, h);
    }
    // 3) Image overlay placeholder.
    if (ed.image) {
      const w = W * ed.image.w, h = w * 0.6;
      const x = (W - w) * ed.image.x, y = (H - h) * ed.image.y;
      ctx.strokeStyle = "rgba(139,92,246,.9)";
      ctx.setLineDash([6, 4]);
      ctx.lineWidth = 2;
      ctx.strokeRect(x, y, w, h);
      ctx.setLineDash([]);
      ctx.fillStyle = "rgba(139,92,246,.18)";
      ctx.fillRect(x, y, w, h);
      ctx.fillStyle = "#ffb239";
      ctx.font = `600 ${Math.max(11, H * 0.022)}px "Segoe UI"`;
      ctx.fillText(ed.image.path.split(/[\\/]/).pop() ?? "image", x + 8, y + 20);
    }
    // 4) Text overlays (same placement formula as the FFmpeg export).
    const ot = outTime(video.currentTime);
    for (const tx of ed.texts) {
      if (!tx.text.trim()) continue;
      if (tx.start !== null && ot < tx.start) continue;
      if (tx.end !== null && ot > tx.end) continue;
      const size = Math.max(8, H * tx.size);
      ctx.font = `${tx.bold ? 700 : 500} ${size}px "Segoe UI", "Segoe UI Emoji"`;
      ctx.textBaseline = "top";
      const tw = ctx.measureText(tx.text).width;
      const x = (W - tw) * tx.x;
      const y = (H - size) * tx.y;
      if (tx.background) {
        const pad = size / 3;
        ctx.fillStyle = "rgba(0,0,0,.45)";
        ctx.fillRect(x - pad, y - pad, tw + pad * 2, size + pad * 2);
      }
      ctx.lineWidth = Math.max(1, size / 7);
      ctx.strokeStyle = "rgba(0,0,0,.55)";
      ctx.lineJoin = "round";
      ctx.strokeText(tx.text, x, y);
      ctx.fillStyle = tx.color;
      ctx.fillText(tx.text, x, y);
      if (tx.id === selText && tab === "text") {
        ctx.strokeStyle = "rgba(139,92,246,.95)";
        ctx.lineWidth = 2;
        ctx.strokeRect(x - 6, y - 6, tw + 12, size + 12);
      }
    }
  }

  // ---------------------------------------------------------------- interactions
  function canvasPoint(e: MouseEvent) {
    const r = canvas!.getBoundingClientRect();
    return { x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height };
  }

  let dragText = false;
  function onCanvasDown(e: MouseEvent) {
    if (cropping) return startCrop(e);
    if (tab === "text" && selText) {
      dragText = true;
      snapshot();
      moveText(e);
    } else if (ed.canvas !== "source" && ed.fit !== "fill") {
      draggingFg = true;
      snapshot();
    }
  }
  let draggingFg = false;
  function onCanvasMove(e: MouseEvent) {
    if (cropDrag) return moveCrop(e);
    if (dragText) moveText(e);
    else if (draggingFg) {
      const p = canvasPoint(e);
      ed.fg_y = Math.max(0, Math.min(1, p.y));
      draw();
    }
  }
  function onUp() {
    dragText = false;
    draggingFg = false;
    if (cropDrag) endCrop();
  }
  function moveText(e: MouseEvent) {
    const p = canvasPoint(e);
    const tx = ed.texts.find((x) => x.id === selText);
    if (tx) {
      tx.x = Math.max(0, Math.min(1, p.x));
      tx.y = Math.max(0, Math.min(1, p.y));
      draw();
    }
  }

  // Crop rectangle (normalized source coordinates)
  let cropRect = $state({ x: 0, y: 0, w: 1, h: 1 });
  let cropDrag: { mode: string; ox: number; oy: number; start: { x: number; y: number; w: number; h: number } } | null = null;
  function beginCropMode() {
    cropRect = ed.crop ? { ...ed.crop } : { x: 0, y: 0, w: 1, h: 1 };
    cropping = true;
    stop();
    setTimeout(draw);
  }
  function applyCrop(rect: { x: number; y: number; w: number; h: number } | null) {
    commit(() => (ed.crop = rect && (rect.w < 0.999 || rect.h < 0.999) ? rect : null));
    cropping = false;
    setTimeout(draw);
  }
  function cropPreset(ratio: number) {
    // Centered crop with the given output aspect ratio (e.g. 9:16 straight from a 16:9 source).
    const srcRatio = srcW / srcH;
    let w = 1, h = 1;
    if (ratio < srcRatio) w = ratio / srcRatio;
    else h = srcRatio / ratio;
    cropRect = { x: (1 - w) / 2, y: (1 - h) / 2, w, h };
  }
  function startCrop(e: MouseEvent) {
    const p = canvasPoint(e);
    const r = cropRect;
    const inside = p.x > r.x && p.x < r.x + r.w && p.y > r.y && p.y < r.y + r.h;
    const nearCorner = Math.abs(p.x - (r.x + r.w)) < 0.04 && Math.abs(p.y - (r.y + r.h)) < 0.04;
    cropDrag = { mode: nearCorner ? "resize" : inside ? "move" : "new", ox: p.x, oy: p.y, start: { ...r } };
    if (cropDrag.mode === "new") cropRect = { x: p.x, y: p.y, w: 0.01, h: 0.01 };
  }
  function moveCrop(e: MouseEvent) {
    if (!cropDrag) return;
    const p = canvasPoint(e);
    const s = cropDrag.start;
    const clamp = (v: number) => Math.max(0, Math.min(1, v));
    if (cropDrag.mode === "move") {
      cropRect = { ...s, x: clamp(Math.min(1 - s.w, s.x + p.x - cropDrag.ox)), y: clamp(Math.min(1 - s.h, s.y + p.y - cropDrag.oy)) };
    } else if (cropDrag.mode === "resize") {
      cropRect = { ...s, w: clamp(Math.max(0.05, p.x - s.x)), h: clamp(Math.max(0.05, p.y - s.y)) };
    } else {
      const x0 = Math.min(cropDrag.ox, p.x), y0 = Math.min(cropDrag.oy, p.y);
      cropRect = { x: clamp(x0), y: clamp(y0), w: Math.max(0.05, Math.abs(p.x - cropDrag.ox)), h: Math.max(0.05, Math.abs(p.y - cropDrag.oy)) };
    }
  }
  function endCrop() {
    cropDrag = null;
  }

  // Timeline
  let dragHandle: { seg: number; edge: "start" | "end" } | null = null;
  function barTime(e: MouseEvent) {
    const r = bar!.getBoundingClientRect();
    return Math.max(0, Math.min(dur, ((e.clientX - r.left) / r.width) * dur));
  }
  function onBarDown(e: MouseEvent) {
    const target = e.target as HTMLElement;
    if (target.dataset.handle) {
      snapshot();
      dragHandle = { seg: Number(target.dataset.seg), edge: target.dataset.handle as "start" | "end" };
      return;
    }
    scrubbing = true;
    seek(barTime(e));
  }
  let scrubbing = false;
  function onWinMove(e: MouseEvent) {
    onCanvasMove(e);
    if (dragHandle) {
      const time = barTime(e);
      const s = ed.segments[dragHandle.seg];
      const prev = ed.segments[dragHandle.seg - 1];
      const next = ed.segments[dragHandle.seg + 1];
      if (dragHandle.edge === "start") s.start = Math.max(prev ? prev.end : 0, Math.min(s.end - 0.2, time));
      else s.end = Math.min(next ? next.start : dur, Math.max(s.start + 0.2, time));
      seek(dragHandle.edge === "start" ? s.start : s.end);
    } else if (scrubbing) seek(barTime(e));
  }
  function onWinUp() {
    onUp();
    dragHandle = null;
    scrubbing = false;
  }

  function split() {
    const i = segAt(t);
    if (i < 0) return;
    const s = ed.segments[i];
    if (t - s.start < 0.15 || s.end - t < 0.15) return;
    commit(() => ed.segments.splice(i, 1, { start: s.start, end: t, speed: s.speed }, { start: t, end: s.end, speed: s.speed }));
    selSeg = i + 1;
  }
  function removeSeg() {
    if (ed.segments.length <= 1) return store.toast("A video needs at least one section", "info");
    commit(() => ed.segments.splice(selSeg, 1));
    selSeg = Math.max(0, selSeg - 1);
  }
  function setSpeed(v: number) {
    commit(() => (ed.segments[selSeg].speed = v));
  }
  function trimTo(edge: "in" | "out") {
    const s = ed.segments[selSeg];
    if (!s) return;
    commit(() => {
      if (edge === "in" && t < s.end - 0.2) s.start = t;
      if (edge === "out" && t > s.start + 0.2) s.end = t;
    });
  }

  function addText() {
    const id = Math.random().toString(36).slice(2, 9);
    commit(() => ed.texts.push({ id, text: "Your caption", x: 0.5, y: ed.canvas === "9:16" ? 0.18 : 0.1, size: 0.055, color: "#FFFFFF", background: false, bold: true, start: null, end: null }));
    selText = id;
    tab = "text";
  }

  async function pickImage() {
    const file = (await open({ multiple: false, title: "Choose an image or GIF", filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }] })) as string | null;
    if (file) commit(() => (ed.image = { path: file, x: 0.95, y: 0.05, w: 0.22 }));
  }

  function setPreset(p: string) {
    fmt.preset = p;
    if (p === "tiktok") {
      if (ed.canvas === "source") commit(() => (ed.canvas = "9:16"));
      fmt.codec = "h264";
      fmt.fps = Math.min(60, clip?.fps || 60);
      fmt.quality = "high";
    } else if (p === "discord") {
      fmt.codec = "h264";
      fmt.quality = "small";
      fmt.height = 720;
      fmt.fps = Math.min(60, clip?.fps || 60);
    } else if (p === "gif") {
      fmt.fps = 20;
    } else {
      fmt.quality = "high";
      fmt.height = 0;
      fmt.fps = 0;
    }
  }

  async function doExport() {
    if (!clip) return;
    const isVertical = ed.canvas === "9:16";
    const body = {
      clip_id: clip.id,
      title: fmt.title,
      segments: ed.segments,
      crop: ed.crop,
      rotate: ed.rotate,
      canvas: ed.canvas,
      fit: ed.fit,
      fg_scale: ed.fg_scale,
      fg_y: ed.fg_y,
      texts: ed.texts.map(({ id, ...rest }) => rest),
      image: ed.image,
      tracks: ed.tracks.map((x) => ({ index: x.index, volume: x.volume, muted: x.muted })),
      output: {
        codec: fmt.codec,
        quality: fmt.quality,
        fps: fmt.fps,
        format: fmt.preset === "gif" ? "gif" : "mp4",
        width: fmt.preset === "tiktok" && isVertical ? 1080 : 0,
        height: fmt.preset === "tiktok" && isVertical ? 1920 : ed.canvas === "source" ? fmt.height : 0,
        audio_kbps: 192,
      },
    };
    try {
      const r = await api.post<{ job: string }>("/api/export", body);
      exportJob = r.job;
      await store.refreshJobs();
      tab = "export";
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  function onKey(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT") return;
    const k = e.key.toLowerCase();
    if (k === " ") { e.preventDefault(); toggle(); }
    else if (e.ctrlKey && k === "z") { e.preventDefault(); e.shiftKey ? redo() : undo(); }
    else if (e.ctrlKey && k === "y") { e.preventDefault(); redo(); }
    else if (k === "s" && !e.ctrlKey) split();
    else if (k === "delete" || k === "backspace") removeSeg();
    else if (k === "i") trimTo("in");
    else if (k === "o") trimTo("out");
    else if (k === "arrowleft") seek(t - (e.shiftKey ? 1 : 1 / (clip?.fps || 60)));
    else if (k === "arrowright") seek(t + (e.shiftKey ? 1 : 1 / (clip?.fps || 60)));
  }

  $effect(() => {
    // Redraw whenever the edit or tab changes.
    void JSON.stringify(ed);
    void tab;
    void selText;
    untrack(() => draw());
    untrack(() => applyGains());
  });

  onMount(() => {
    if (clip) init();
  });
  onDestroy(() => {
    cancelAnimationFrame(raf);
    for (const s of stemEls) {
      s.el.pause();
      s.el.src = "";
    }
    audioCtx?.close();
  });

  async function pickClip() {
    const list = await api.get<Clip[]>("/api/clips?limit=60");
    pickerClips = list.filter((c) => c.kind !== "screenshot" && c.exists);
  }
  let pickerClips = $state<Clip[]>([]);
  $effect(() => {
    if (!clip) untrack(() => pickClip());
  });
</script>

<svelte:window onkeydown={onKey} onmousemove={onWinMove} onmouseup={onWinUp} />

{#if !clip}
  <div class="pick">
    <h1>Editor</h1>
    <p class="muted">Choose a clip to edit.</p>
    <div class="pick-grid">
      {#each pickerClips as c (c.id)}
        <button class="pick-item" onclick={() => store.openEditor(c)}>
          <img src={absUrl(`/api/clips/${c.id}/thumb`)} alt="" />
          <span>{clipTitle(c)}</span>
          <span class="faint">{fmtDur(c.duration_ms)}</span>
        </button>
      {/each}
    </div>
  </div>
{:else}
  <div class="editor">
    <div class="top">
      <button class="btn ghost sm" onclick={() => { store.editorClip = null; store.go("library"); }}><Icon name="x" />Close</button>
      <div class="ttl"><b>{clipTitle(clip)}</b><span class="faint">{srcW}×{srcH}</span></div>
      <div class="spacer"></div>
      <button class="btn ghost icon sm" onclick={undo} disabled={!past.length} title="Undo (Ctrl+Z)"><Icon name="undo" /></button>
      <button class="btn ghost icon sm" onclick={redo} disabled={!future.length} title="Redo (Ctrl+Y)"><Icon name="redo" /></button>
      <button class="btn primary" onclick={() => (tab = "export")}><Icon name="download" />Export</button>
    </div>

    <div class="work">
      <div class="stage" bind:this={stage}>
        <!-- svelte-ignore a11y_media_has_caption -->
        <video bind:this={video} src={mediaUrl(clip)} preload="auto" playsinline onloadeddata={draw} onseeked={draw} onpause={() => (playing = false)} style="display:none" crossorigin="anonymous"></video>
        <div class="canvas-wrap">
          <canvas bind:this={canvas} onmousedown={onCanvasDown} class:crop={cropping} class:movable={!cropping && (tab === "text" ? !!selText : ed.canvas !== "source" && ed.fit !== "fill")}></canvas>
          {#if cropping}
            <div class="crop-box" style="left:{cropRect.x * 100}%;top:{cropRect.y * 100}%;width:{cropRect.w * 100}%;height:{cropRect.h * 100}%">
              <span class="corner"></span>
            </div>
          {/if}
        </div>
        {#if cropping}
          <div class="crop-bar fade-up">
            <span class="muted">Drag to select · drag inside to move · corner to resize</span>
            <button class="chip" onclick={() => cropPreset(9 / 16)}>9:16</button>
            <button class="chip" onclick={() => cropPreset(1)}>1:1</button>
            <button class="chip" onclick={() => cropPreset(4 / 5)}>4:5</button>
            <button class="chip" onclick={() => cropPreset(16 / 9)}>16:9</button>
            <button class="btn sm" onclick={() => applyCrop(null)}>Reset</button>
            <button class="btn sm" onclick={() => { cropping = false; draw(); }}>Cancel</button>
            <button class="btn sm primary" onclick={() => applyCrop(cropRect)}>Apply crop</button>
          </div>
        {/if}
      </div>

      <aside class="tools">
        <div class="tabs">
          {#each [["layout", "Layout"], ["text", "Text"], ["audio", "Audio"], ["export", "Export"]] as [id, label]}
            <button class:on={tab === id} onclick={() => (tab = id as typeof tab)}>{label}</button>
          {/each}
        </div>
        <div class="tool-body">
          {#if tab === "layout"}
            <div class="group">
              <div class="label">Canvas</div>
              <div class="grid4">
                {#each [["source", "Original"], ["9:16", "9:16"], ["1:1", "1:1"], ["16:9", "16:9"]] as [id, l]}
                  <button class="opt" class:on={ed.canvas === id} onclick={() => commit(() => (ed.canvas = id))}>{l}</button>
                {/each}
              </div>
              {#if ed.canvas === "9:16"}<div class="hint">TikTok, Reels and Shorts format (1080×1920).</div>{/if}
            </div>
            {#if ed.canvas !== "source"}
              <div class="group">
                <div class="label">Fill</div>
                <div class="grid3">
                  <button class="opt" class:on={ed.fit === "blur"} onclick={() => commit(() => (ed.fit = "blur"))}>Blurred</button>
                  <button class="opt" class:on={ed.fit === "black"} onclick={() => commit(() => (ed.fit = "black"))}>Black</button>
                  <button class="opt" class:on={ed.fit === "fill"} onclick={() => commit(() => (ed.fit = "fill"))}>Zoom fill</button>
                </div>
              </div>
              {#if ed.fit !== "fill"}
                <div class="group">
                  <div class="label">Gameplay size <span class="faint">{Math.round(ed.fg_scale * 100)}%</span></div>
                  <input type="range" min="0.5" max="2.5" step="0.01" value={ed.fg_scale} onpointerdown={snapshot} oninput={(e) => (ed.fg_scale = Number((e.currentTarget as HTMLInputElement).value))} />
                  <div class="label">Vertical position</div>
                  <input type="range" min="0" max="1" step="0.01" value={ed.fg_y} onpointerdown={snapshot} oninput={(e) => (ed.fg_y = Number((e.currentTarget as HTMLInputElement).value))} />
                  <div class="hint">Tip: drag the gameplay up or down on the preview. Use Crop to reframe (e.g. zoom into your crosshair).</div>
                </div>
              {/if}
            {/if}
            <div class="group">
              <div class="label">Frame</div>
              <div class="grid2">
                <button class="btn sm" onclick={beginCropMode}><Icon name="crop" />{ed.crop ? "Edit crop" : "Crop / zoom"}</button>
                <button class="btn sm" onclick={() => commit(() => (ed.rotate = (ed.rotate + 90) % 360))}><Icon name="rotate" />Rotate {ed.rotate ? `(${ed.rotate}°)` : ""}</button>
              </div>
              {#if ed.crop}<button class="btn sm ghost" onclick={() => commit(() => (ed.crop = null))}>Remove crop</button>{/if}
            </div>
            <div class="group">
              <div class="label">Overlay image / GIF</div>
              {#if ed.image}
                <div class="row"><span class="faint ell">{ed.image.path.split(/[\\/]/).pop()}</span><div class="spacer"></div><button class="btn sm ghost" onclick={() => commit(() => (ed.image = null))}>Remove</button></div>
                <div class="label">Size</div>
                <input type="range" min="0.05" max="1" step="0.01" value={ed.image.w} onpointerdown={snapshot} oninput={(e) => ed.image && (ed.image.w = Number((e.currentTarget as HTMLInputElement).value))} />
                <div class="grid2">
                  <label class="mini">X<input type="range" min="0" max="1" step="0.01" value={ed.image.x} oninput={(e) => ed.image && (ed.image.x = Number((e.currentTarget as HTMLInputElement).value))} /></label>
                  <label class="mini">Y<input type="range" min="0" max="1" step="0.01" value={ed.image.y} oninput={(e) => ed.image && (ed.image.y = Number((e.currentTarget as HTMLInputElement).value))} /></label>
                </div>
              {:else}
                <button class="btn sm" onclick={pickImage}><Icon name="image" />Add image</button>
              {/if}
            </div>
          {:else if tab === "text"}
            <button class="btn sm" onclick={addText}><Icon name="plus" />Add text / caption</button>
            {#each ed.texts as tx (tx.id)}
              <div class="text-item" class:sel={selText === tx.id}>
                <div class="row">
                  <input value={tx.text} onfocus={() => { selText = tx.id; snapshot(); }} oninput={(e) => (tx.text = (e.currentTarget as HTMLInputElement).value)} />
                  <button class="btn ghost icon sm" onclick={() => commit(() => (ed.texts = ed.texts.filter((x) => x.id !== tx.id)))}><Icon name="trash" /></button>
                </div>
                {#if selText === tx.id}
                  <div class="label">Size</div>
                  <input type="range" min="0.02" max="0.15" step="0.005" value={tx.size} onpointerdown={snapshot} oninput={(e) => (tx.size = Number((e.currentTarget as HTMLInputElement).value))} />
                  <div class="row wrap">
                    <input type="color" value={tx.color} onchange={(e) => commit(() => (tx.color = (e.currentTarget as HTMLInputElement).value))} />
                    <label class="mini-check"><input type="checkbox" checked={tx.bold} onchange={(e) => commit(() => (tx.bold = (e.currentTarget as HTMLInputElement).checked))} />Bold</label>
                    <label class="mini-check"><input type="checkbox" checked={tx.background} onchange={(e) => commit(() => (tx.background = (e.currentTarget as HTMLInputElement).checked))} />Background</label>
                  </div>
                  <div class="grid2">
                    <button class="btn sm" onclick={() => commit(() => (tx.start = Math.round(outTime(t) * 100) / 100))}>Start here{tx.start !== null ? ` (${tx.start.toFixed(1)}s)` : ""}</button>
                    <button class="btn sm" onclick={() => commit(() => (tx.end = Math.round(outTime(t) * 100) / 100))}>End here{tx.end !== null ? ` (${tx.end.toFixed(1)}s)` : ""}</button>
                  </div>
                  {#if tx.start !== null || tx.end !== null}<button class="btn sm ghost" onclick={() => commit(() => { tx.start = null; tx.end = null; })}>Show for whole video</button>{/if}
                  <div class="hint">Drag on the preview to position this text.</div>
                {:else}
                  <button class="btn sm ghost" onclick={() => (selText = tx.id)}>Edit style & position</button>
                {/if}
              </div>
            {:else}
              <div class="hint">Add captions like "1v4 CLUTCH". Emoji are supported.</div>
            {/each}
          {:else if tab === "audio"}
            {#if ed.tracks.length > 1}
              <div class="hint">This clip has separate tracks. Changes preview live and apply to the export.</div>
            {:else}
              <div class="hint">This clip has a single audio track. Separate tracks (Game / Voice / Mic) are recorded automatically in new clips.</div>
            {/if}
            {#each ed.tracks as tr (tr.index)}
              <div class="track">
                <div class="row">
                  <b>{tr.title}</b>
                  <div class="spacer"></div>
                  <span class="tabular faint">{tr.muted ? "muted" : Math.round(tr.volume * 100) + "%"}</span>
                  <button class="btn ghost icon sm" onclick={() => commit(() => (tr.muted = !tr.muted))}><Icon name={tr.muted ? "volumeX" : "volume"} /></button>
                </div>
                <input type="range" min="0" max="2" step="0.01" value={tr.volume} disabled={tr.muted} onpointerdown={snapshot} oninput={(e) => (tr.volume = Number((e.currentTarget as HTMLInputElement).value))} />
              </div>
            {/each}
          {:else}
            <div class="group">
              <div class="label">Format</div>
              <div class="grid2">
                <button class="opt big" class:on={fmt.preset === "tiktok"} onclick={() => setPreset("tiktok")}><b>TikTok / Shorts</b><span>1080×1920 · H.264</span></button>
                <button class="opt big" class:on={fmt.preset === "source"} onclick={() => setPreset("source")}><b>Original</b><span>Best quality</span></button>
                <button class="opt big" class:on={fmt.preset === "discord"} onclick={() => setPreset("discord")}><b>Small</b><span>720p · easy sharing</span></button>
                <button class="opt big" class:on={fmt.preset === "gif"} onclick={() => setPreset("gif")}><b>GIF</b><span>Silent loop</span></button>
              </div>
            </div>
            {#if fmt.preset !== "gif"}
              <div class="group">
                <div class="grid2">
                  <label class="mini">Codec
                    <select bind:value={fmt.codec}><option value="h264">H.264 (most compatible)</option><option value="hevc">HEVC (smaller)</option><option value="av1">AV1 (smallest)</option></select>
                  </label>
                  <label class="mini">Quality
                    <select bind:value={fmt.quality}><option value="high">High</option><option value="medium">Medium</option><option value="small">Small file</option></select>
                  </label>
                  <label class="mini">Frame rate
                    <select bind:value={fmt.fps}><option value={0}>Same as clip</option><option value={30}>30 fps</option><option value={60}>60 fps</option><option value={120}>120 fps</option></select>
                  </label>
                  {#if ed.canvas === "source"}
                    <label class="mini">Resolution
                      <select bind:value={fmt.height}><option value={0}>Same as clip</option><option value={2160}>2160p</option><option value={1440}>1440p</option><option value={1080}>1080p</option><option value={720}>720p</option></select>
                    </label>
                  {/if}
                </div>
              </div>
            {/if}
            <label class="mini">File name<input bind:value={fmt.title} /></label>
            <div class="summary">
              <span>Length</span><b class="tabular">{fmtDur(outDuration * 1000)}</b>
              <span>Watermark</span><b>None, ever</b>
            </div>
            {#if job && job.state !== "done" && job.state !== "failed" && job.state !== "cancelled"}
              <div class="progress"><div style="width:{job.progress * 100}%"></div></div>
              <div class="row"><span class="muted">{job.message || "Exporting…"} {Math.round(job.progress * 100)}%</span><div class="spacer"></div><button class="btn sm" onclick={() => api.del(`/api/jobs/${job.id}`)}>Cancel</button></div>
            {:else if job?.state === "done"}
              <div class="done fade-up">
                <div class="row"><Icon name="check" /><b>Export finished</b></div>
                <div class="grid2">
                  <button class="btn sm" onclick={async () => { const c = await api.get<Clip>(`/api/clips/${job.result.clip_id}`); store.openShare(c, "phone"); }}><Icon name="phone" />Send to phone</button>
                  <button class="btn sm" onclick={() => api.post(`/api/clips/${job.result.clip_id}/reveal`)}><Icon name="folder" />Show file</button>
                </div>
              </div>
              <button class="btn primary lg" onclick={doExport}><Icon name="download" />Export again</button>
            {:else}
              {#if job?.state === "failed"}<div class="err">Export failed: {job.message}</div>{/if}
              <button class="btn primary lg" onclick={doExport}><Icon name="download" />Export video</button>
            {/if}
          {/if}
        </div>
      </aside>
    </div>

    <div class="timeline">
      <div class="controls">
        <button class="btn icon" onclick={toggle} title="Play/Pause (Space)"><Icon name={playing ? "pause" : "play"} /></button>
        <span class="tabular tc">{timecode(outTime(t))} <span class="faint">/ {timecode(outDuration)}</span></span>
        <div class="spacer"></div>
        <button class="btn sm" onclick={() => trimTo("in")} title="Trim section start to playhead (I)">Set start</button>
        <button class="btn sm" onclick={() => trimTo("out")} title="Trim section end to playhead (O)">Set end</button>
        <button class="btn sm" onclick={split} title="Split at playhead (S)"><Icon name="split" />Split</button>
        <button class="btn sm" onclick={removeSeg} title="Remove section (Delete)"><Icon name="trash" />Remove</button>
        <select class="speed" value={ed.segments[selSeg]?.speed ?? 1} onchange={(e) => setSpeed(Number((e.currentTarget as HTMLSelectElement).value))} title="Speed of the selected section">
          {#each [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3] as v}<option value={v}>{v === 1 ? "1× speed" : v < 1 ? `${v}× slow-mo` : `${v}×`}</option>{/each}
        </select>
      </div>
      <div class="bar" bind:this={bar} role="slider" tabindex="-1" aria-valuenow={t} onmousedown={onBarDown}>
        {#each ed.segments as s, i}
          <div class="seg" class:sel={i === selSeg} style="left:{(s.start / dur) * 100}%;width:{((s.end - s.start) / dur) * 100}%">
            {#if s.speed !== 1}<span class="spd">{s.speed}×</span>{/if}
            <span class="handle l" data-handle="start" data-seg={i}></span>
            <span class="handle r" data-handle="end" data-seg={i}></span>
          </div>
        {/each}
        {#each clip.bookmarks as b}<span class="bm" style="left:{(b / 1000 / dur) * 100}%"></span>{/each}
        <div class="head" style="left:{(t / dur) * 100}%"></div>
      </div>
      <div class="keys faint">Space play · S split · I/O set start/end · Del remove · ←/→ frame step · Ctrl+Z undo</div>
    </div>
  </div>
{/if}

<style>
  .pick { height: 100%; overflow-y: auto; padding: 22px 28px 110px; }
  .pick .muted { margin: 6px 0 22px; font-size: 14.5px; }
  .pick-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(232px, 1fr)); gap: 20px 18px; }
  .pick-item { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0; border: 0; background: none; color: var(--text); font-size: 14px; font-weight: 600; text-align: left; cursor: pointer; animation: fade-up 480ms var(--ease) both; }
  .pick-item .faint { font-size: 12.5px; font-weight: 500; }
  .pick-item img { width: 100%; margin-bottom: 7px; aspect-ratio: 16 / 9; object-fit: cover; border-radius: 14px; background: var(--panel); transition: transform 520ms var(--spring); }
  .pick-item:hover img { transform: translateY(-4px); }
  .editor {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .ttl {
    display: flex;
    flex-direction: column;
    line-height: 1.2;
    margin-left: 6px;
    min-width: 0;
  }
  .ttl b {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 480px;
  }
  .ttl span {
    font-size: 11.5px;
  }
  .work {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .stage {
    flex: 1;
    min-width: 0;
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 18px;
    background: var(--bg-2);
  }
  .canvas-wrap {
    position: relative;
    max-width: 100%;
    max-height: 100%;
    display: flex;
  }
  canvas {
    max-width: 100%;
    max-height: calc(100vh - 330px);
    border-radius: 8px;
    box-shadow: 0 0 0 1px var(--line), 0 20px 50px rgba(0, 0, 0, 0.5);
    background: #000;
  }
  canvas.movable {
    cursor: grab;
  }
  canvas.crop {
    cursor: crosshair;
  }
  .crop-box {
    position: absolute;
    border: 2px solid white;
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.55);
    pointer-events: none;
    border-radius: 2px;
  }
  .corner {
    position: absolute;
    right: -6px;
    bottom: -6px;
    width: 12px;
    height: 12px;
    background: white;
    border-radius: 3px;
  }
  .crop-bar {
    position: absolute;
    bottom: 14px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 12px;
    background: var(--panel);
    border: 1px solid var(--line-2);
    box-shadow: var(--shadow);
    font-size: 12.5px;
  }
  .tools {
    width: 330px;
    flex: none;
    display: flex;
    flex-direction: column;
    border-left: 1px solid var(--line);
    background: var(--bg);
  }
  .tabs {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    padding: 8px;
    gap: 4px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    height: 32px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
  }
  .tabs button.on {
    background: var(--raise);
    color: var(--text);
  }
  .tool-body {
    flex: 1;
    overflow-y: auto;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .label {
    font-size: 12px;
    font-weight: 600;
    color: var(--dim);
    display: flex;
    justify-content: space-between;
  }
  .hint {
    font-size: 12px;
    color: var(--dim);
    line-height: 1.5;
  }
  .grid2,
  .grid3,
  .grid4 {
    display: grid;
    gap: 6px;
  }
  .grid2 {
    grid-template-columns: 1fr 1fr;
  }
  .grid3 {
    grid-template-columns: repeat(3, 1fr);
  }
  .grid4 {
    grid-template-columns: repeat(4, 1fr);
  }
  .opt {
    height: 34px;
    border-radius: 9px;
    border: 1px solid var(--line);
    background: var(--bg-2);
    color: var(--text-2);
    font-weight: 560;
    font-size: 12.5px;
    cursor: pointer;
    transition: all var(--t);
  }
  .opt.on {
    border-color: var(--accent-line);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .opt.big {
    height: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    text-align: left;
  }
  .opt.big span {
    font-size: 11.5px;
    color: var(--dim);
    font-weight: 500;
  }
  input[type="range"] {
    width: 100%;
    accent-color: var(--accent);
  }
  input[type="color"] {
    width: 38px;
    height: 30px;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
  }
  .mini {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--dim);
    font-weight: 560;
  }
  .mini-check {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12.5px;
    color: var(--text-2);
  }
  .wrap {
    flex-wrap: wrap;
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
  }
  .text-item,
  .track {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
  }
  .text-item.sel {
    border-color: var(--accent-line);
  }
  .summary {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 6px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    font-size: 12.5px;
  }
  .summary span {
    color: var(--dim);
  }
  .progress {
    height: 8px;
    border-radius: 8px;
    background: var(--bg-2);
    overflow: hidden;
  }
  .progress div {
    height: 100%;
    background: var(--accent);
    transition: width 250ms;
  }
  .done {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: 12px;
    border: 1px solid rgba(34, 197, 94, 0.35);
    background: rgba(34, 197, 94, 0.07);
  }
  .done :global(.icon) {
    color: var(--ok);
  }
  .err {
    color: var(--danger-text);
    font-size: 12.5px;
  }
  .timeline {
    flex: none;
    padding: 10px 16px 12px;
    border-top: 1px solid var(--line);
    background: var(--bg);
  }
  .controls {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 10px;
  }
  .tc {
    font-size: 13px;
    margin-left: 4px;
  }
  .speed {
    width: 140px;
    height: 30px;
    padding: 4px 28px 4px 9px;
    font-size: 12.5px;
  }
  .bar {
    position: relative;
    height: 46px;
    border-radius: 10px;
    background: var(--panel);
    border: 1px solid var(--line);
    cursor: pointer;
    outline: none;
  }
  .seg {
    position: absolute;
    top: 3px;
    bottom: 3px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 34%, var(--bg));
    border: 1px solid var(--accent-line);
  }
  .seg.sel {
    background: color-mix(in srgb, var(--accent) 58%, var(--bg));
    border-color: var(--accent);
  }
  .spd {
    position: absolute;
    top: 3px;
    left: 12px;
    font-size: 11px;
    font-weight: 700;
    color: var(--text);
  }
  .handle {
    position: absolute;
    top: -1px;
    bottom: -1px;
    width: 10px;
    background: var(--accent);
    cursor: ew-resize;
  }
  .handle.l {
    left: -1px;
    border-radius: 6px 0 0 6px;
  }
  .handle.r {
    right: -1px;
    border-radius: 0 6px 6px 0;
  }
  .bm {
    position: absolute;
    top: -4px;
    width: 3px;
    height: 10px;
    margin-left: -1px;
    background: var(--accent-2);
    border-radius: 2px;
    pointer-events: none;
  }
  .head {
    position: absolute;
    top: -6px;
    bottom: -6px;
    width: 2px;
    margin-left: -1px;
    background: var(--ink);
    pointer-events: none;
  }
  .keys {
    font-size: 11.5px;
    margin-top: 8px;
  }
</style>
