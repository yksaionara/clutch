<script lang="ts">
  // The small window shown while Clutch updates itself (clutch-ui --updater).
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, connect } from "./lib/api";
  import Icon from "./components/Icon.svelte";

  let { from, to }: { from: string; to: string } = $props();
  type Progress = { phase: "idle" | "downloading" | "verifying" | "ready" | "error"; received: number; total: number; error: string };

  const win = getCurrentWindow();
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const mb = (n: number) => (n / 1e6).toFixed(1);
  const RING = 2 * Math.PI * 88;

  let step = $state<"download" | "install" | "done" | "error">("download");
  let received = $state(0);
  let total = $state(0);
  let speed = $state(0);
  let verifying = $state(false);
  let error = $state("");
  // A failed setup can't be retried from here: the recorder it was talking to is gone.
  let canRetry = $state(true);
  let leaving = $state(false);

  const pct = $derived(total ? Math.min(1, received / total) : 0);
  const title = $derived({ download: "Updating Clutch", install: "Installing", done: "You're up to date", error: "Update didn't finish" }[step]);
  const detail = $derived.by(() => {
    if (step === "install") return "This takes a few seconds";
    if (step === "done") return "Opening Clutch…";
    if (step === "error") return error;
    if (verifying) return "Checking the download…";
    if (!received) return "Connecting…";
    return `${mb(received)} of ${mb(total)} MB${speed > 0 ? ` · ${mb(speed)} MB/s` : ""}`;
  });

  function fail(message: string, retry: boolean) {
    error = message;
    canRetry = retry;
    step = "error";
  }

  async function run() {
    let misses = 0;
    let last = { at: performance.now(), bytes: 0 };
    while (!leaving) {
      let p: Progress;
      try {
        p = await api.get<Progress>("/api/update/progress");
        misses = 0;
      } catch {
        if (++misses > 12) return fail("Clutch closed before the update was ready.", false);
        await wait(250);
        continue;
      }
      if (leaving) return;
      received = p.received;
      total = p.total;
      verifying = p.phase === "verifying";
      const now = performance.now();
      if (now - last.at > 700) {
        speed = ((p.received - last.bytes) / (now - last.at)) * 1000;
        last = { at: now, bytes: p.received };
      }
      if (p.phase === "error") return fail(p.error, true);
      if (p.phase === "idle") return fail("The update was stopped.", true);
      if (p.phase === "ready") break;
      await wait(150);
    }
    if (leaving) return;
    received = total;
    await wait(450); // let the ring close
    step = "install";
    try {
      await invoke("run_installer");
    } catch (e) {
      return fail(String(e), false);
    }
    step = "done";
    await wait(1100);
    await openClutch();
  }

  async function retry() {
    received = 0;
    speed = 0;
    verifying = false;
    step = "download";
    try {
      await api.post("/api/update/install", { window: false });
    } catch (e) {
      return fail(String((e as Error).message ?? e), true);
    }
    run();
  }

  async function openClutch() {
    leaving = true;
    try {
      await invoke("open_clutch");
    } catch (e) {
      leaving = false;
      return fail(String(e), false);
    }
    await wait(1200); // until the new window is there
    win.close();
  }

  async function cancel() {
    leaving = true;
    await api.post("/api/update/cancel").catch(() => {});
    await openClutch();
  }

  onMount(async () => {
    await connect().catch(() => {});
    await win.show();
    await win.setFocus();
    run();
  });
</script>

<div class="updater {step}" data-tauri-drag-region>
  <div class="glow"></div>
  <div class="ring">
    <svg viewBox="0 0 200 200" aria-hidden="true">
      <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffca57" /><stop offset="1" stop-color="#ff932d" /></linearGradient></defs>
      <circle class="track" cx="100" cy="100" r="88" />
      <circle class="arc" cx="100" cy="100" r="88" stroke-dasharray={step === "install" ? `${RING * 0.28} ${RING}` : `${RING} ${RING}`} stroke-dashoffset={step === "download" ? RING * (1 - pct) : 0} />
    </svg>
    <div class="mark">
      {#if step === "done"}
        <svg class="tick" viewBox="0 0 24 24"><path d="M5 12.5 10 17.5 19 7.5" pathLength="1" /></svg>
      {:else if step === "error"}
        <Icon name="alert" size={58} />
      {:else}
        <!-- The logo's ring turns around its dot. -->
        <svg class="logo" viewBox="200 200 624 624"><path d="M 726.3 344.5 A 272 272 0 1 0 726.3 679.5" /><circle cx="512" cy="512" r="96" /></svg>
      {/if}
    </div>
  </div>

  <h1>{title}</h1>
  <div class="versions"><span>{from}</span><Icon name="arrowRight" size={14} /><b>{to}</b></div>
  <p class="detail tabular" role="status">{detail}</p>

  <div class="actions">
    {#if step === "download"}
      <button class="btn ghost sm" disabled={leaving} onclick={cancel}>Cancel</button>
    {:else if step === "error"}
      <button class="btn" disabled={leaving} onclick={openClutch}>Open Clutch</button>
      {#if canRetry}<button class="btn primary" onclick={retry}>Try again</button>{/if}
    {/if}
  </div>
</div>

<style>
  .updater {
    position: relative;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 48px 28px 24px;
    border: 1px solid var(--line);
    background: var(--bg);
    text-align: center;
    overflow: hidden;
  }
  .updater > :not(.actions) {
    pointer-events: none; /* drag the window from anywhere */
  }
  .glow {
    position: absolute;
    top: -60px;
    width: 420px;
    height: 420px;
    background: radial-gradient(circle, rgba(255, 160, 50, 0.2), transparent 62%);
    animation: breathe 3.2s ease-in-out infinite;
  }
  .error .glow {
    background: radial-gradient(circle, rgba(239, 68, 68, 0.16), transparent 62%);
    animation: none;
  }
  .ring {
    position: relative;
    width: 200px;
    height: 200px;
    flex: none;
  }
  .ring > svg {
    width: 100%;
    height: 100%;
    transform: rotate(-90deg);
  }
  .install .ring > svg {
    animation: spin 1.3s linear infinite;
  }
  .track,
  .arc {
    fill: none;
    stroke-width: 7;
  }
  .track {
    stroke: #232323;
  }
  .arc {
    stroke: url(#g);
    stroke-linecap: round;
    transition: stroke-dashoffset 260ms linear, stroke-dasharray 500ms var(--ease);
  }
  .error .arc {
    stroke: var(--danger);
  }
  .mark {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--accent);
  }
  .error .mark {
    color: #ff8080;
  }
  .logo {
    width: 84px;
    height: 84px;
    overflow: visible;
  }
  .logo path {
    fill: none;
    stroke: currentColor;
    stroke-width: 124;
    stroke-linecap: round;
    transform-origin: 512px 512px;
    animation: turn 2.4s cubic-bezier(0.65, 0, 0.35, 1) infinite;
  }
  .logo circle {
    fill: currentColor;
    transform-origin: 512px 512px;
    animation: beat 2.4s ease-in-out infinite;
  }
  .tick {
    width: 96px;
    height: 96px;
    animation: pop 420ms var(--ease) both;
  }
  .tick path {
    fill: none;
    stroke: currentColor;
    stroke-width: 2.6;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-dasharray: 1;
    animation: draw 460ms 120ms var(--ease) both;
  }
  h1 {
    margin-top: 26px;
    font-size: 21px;
  }
  .versions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    color: var(--dim);
  }
  .versions b {
    color: var(--accent);
  }
  .detail {
    margin: 12px 0 0;
    color: var(--text-2);
    font-size: 13px;
    max-height: 60px;
    overflow: hidden;
  }
  .actions {
    position: relative;
    display: flex;
    gap: 10px;
    margin-top: auto;
    min-height: 36px;
  }
  @keyframes spin {
    from { transform: rotate(-90deg); }
    to { transform: rotate(270deg); }
  }
  @keyframes turn {
    to { transform: rotate(360deg); }
  }
  @keyframes beat {
    50% { transform: scale(0.78); }
  }
  @keyframes breathe {
    50% { opacity: 0.55; transform: scale(1.08); }
  }
  @keyframes pop {
    from { opacity: 0; transform: scale(0.6); }
  }
  @keyframes draw {
    from { stroke-dashoffset: 1; }
  }
  /* The turning logo and ring stay: they are what shows that the update is still working. */
  @media (prefers-reduced-motion: reduce) {
    .glow, .logo circle, .tick { animation: none; }
  }
</style>
