<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Clip, type Job } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { bytes, clipTitle } from "../lib/format";
  import Modal from "../components/Modal.svelte";
  import Icon from "../components/Icon.svelte";

  const clip = store.shareClip as Clip;
  let tab = $state<"phone" | "link">(store.shareMode);
  let lan = $state<{ url: string; qr: string } | null>(null);
  let lanError = $state("");
  let visibility = $state(store.settings?.cloud.default_visibility ?? "unlisted");
  let expires = $state(store.settings?.cloud.default_expiry_days ?? 0);
  let password = $state("");
  let jobId = $state<string | null>(null);
  let link = $state<string | null>(clip.share_url);
  let linkQr = $state("");
  let busy = $state(false);
  const cloudReady = $derived(!!store.settings?.cloud.enabled && !!store.settings?.cloud.endpoint);
  const job = $derived(store.jobs.find((j: Job) => j.id === jobId));

  async function makeLan() {
    lanError = "";
    try {
      lan = await api.post("/api/share/lan", { clip_id: clip.id, minutes: 30 });
    } catch (e) {
      lanError = String((e as Error).message);
    }
  }

  async function qrFor(text: string) {
    linkQr = (await api.get<{ svg: string }>(`/api/qr?text=${encodeURIComponent(text)}`)).svg;
  }

  async function upload() {
    busy = true;
    try {
      const r = await api.post<{ job: string }>("/api/share/cloud", { clip_id: clip.id, visibility, expires_days: Number(expires), password });
      jobId = r.job;
      await store.refreshJobs();
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
    busy = false;
  }

  async function revoke() {
    try {
      await api.del(`/api/share/cloud/${clip.id}`);
      link = null;
      linkQr = "";
      store.toast("Link revoked and the uploaded copy deleted", "ok");
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  async function copy(text: string) {
    await api.post("/api/clipboard", { text });
    store.toast("Copied to clipboard", "ok");
  }

  $effect(() => {
    if (job?.state === "done" && job.result?.url && link !== job.result.url) {
      link = job.result.url;
      qrFor(job.result.url);
    }
  });

  $effect(() => {
    if (tab === "phone" && !lan && !lanError) makeLan();
  });

  onMount(() => {
    if (link) qrFor(link);
  });

  const close = () => (store.shareClip = null);
</script>

<Modal title="Share clip" onclose={close} width={560}>
  <div class="tabs">
    <button class:on={tab === "phone"} onclick={() => (tab = "phone")}><Icon name="phone" />Send to phone</button>
    <button class:on={tab === "link"} onclick={() => (tab = "link")}><Icon name="link" />Share link</button>
  </div>
  <div class="clipname"><b>{clipTitle(clip)}</b> <span class="muted">· {bytes(clip.size)}</span></div>

  {#if tab === "phone"}
    {#if lanError}
      <div class="notice warn"><Icon name="alert" /><div>{lanError}</div></div>
      <button class="btn" onclick={makeLan}>Try again</button>
    {:else if lan}
      <div class="qr-wrap">
        <div class="qr">{@html lan.qr}</div>
        <div class="steps">
          <h3>Scan with your phone's camera</h3>
          <ol>
            <li>Your phone must be on the <b>same Wi-Fi</b> as this PC.</li>
            <li>Tap <b>Download</b> on the page that opens.</li>
            <li>In Safari's downloads, tap the clip → <b>Share → Save Video</b>. It lands in Photos, ready for TikTok.</li>
          </ol>
          <p class="small">Want all your clips? <button class="link" onclick={() => { close(); store.go("phone"); }}>Connect your phone once</button></p>
          <p class="faint small">Direct transfer, nothing goes to the internet. This link works for 30 minutes and only for this clip.</p>
          <button class="url" onclick={() => copy(lan!.url)}><span>{lan.url}</span><Icon name="copy" size={13} /></button>
        </div>
      </div>
      <p class="faint small">First time? Windows may ask to allow Clutch on private networks. Allow it so your phone can connect.</p>
    {:else}
      <div class="muted">Starting phone transfer…</div>
    {/if}
  {:else if !cloudReady}
    <div class="notice"><Icon name="info" /><div>
      <b>Share links need your own storage.</b> Clutch uploads to a free Cloudflare R2 bucket you control (one-time setup, about 5 minutes). Your links play in any browser with a clean player and no watermark.
    </div></div>
    <div class="row">
      <button class="btn primary" onclick={() => { close(); store.openSettings("uploads"); }}>Set up cloud sharing</button>
      <button class="btn" onclick={() => (tab = "phone")}>Send to phone instead</button>
    </div>
  {:else if link}
    <div class="qr-wrap">
      {#if linkQr}<div class="qr">{@html linkQr}</div>{/if}
      <div class="steps">
        <h3>Your link is ready</h3>
        <button class="url big" onclick={() => copy(link!)}><span>{link}</span><Icon name="copy" size={14} /></button>
        <div class="row">
          <button class="btn primary" onclick={() => copy(link!)}><Icon name="copy" />Copy link</button>
          <button class="btn danger" onclick={revoke}><Icon name="trash" />Revoke</button>
        </div>
        <p class="faint small">Anyone with the link can watch{password ? " (password required)" : ""}. Revoking deletes the uploaded copy; your local file stays.</p>
      </div>
    </div>
  {:else if job && job.state !== "failed" && job.state !== "cancelled"}
    <div class="progress-box">
      <div class="row"><b>{job.state === "paused" ? "Paused" : "Uploading…"}</b><div class="spacer"></div><span class="tabular muted">{Math.round(job.progress * 100)}%</span></div>
      <div class="bar"><div style="width:{job.progress * 100}%"></div></div>
      <div class="muted small">{job.message}</div>
      <button class="btn sm" onclick={() => api.del(`/api/jobs/${job.id}`)}>Cancel</button>
    </div>
  {:else}
    {#if job?.state === "failed"}<div class="notice warn"><Icon name="alert" /><div>Upload failed: {job.message}</div></div>{/if}
    <div class="form">
      <label>Who can watch
        <select bind:value={visibility}>
          <option value="unlisted">Anyone with the link</option>
          <option value="public">Public (listed on your share page)</option>
          <option value="private">Only you (needs your admin token)</option>
        </select>
      </label>
      <label>Link expires
        <select bind:value={expires}>
          <option value={0}>Never</option>
          <option value={1}>After 1 day</option>
          <option value={7}>After 7 days</option>
          <option value={30}>After 30 days</option>
        </select>
      </label>
      <label class="full">Password (optional)<input type="password" bind:value={password} placeholder="Leave empty for no password" /></label>
    </div>
    <button class="btn primary lg" onclick={upload} disabled={busy}><Icon name="upload" />Create link</button>
    <p class="faint small">Uploads pause automatically while you're in a game{store.settings?.cloud.upload_while_gaming ? " (currently allowed in-game)" : ""}.</p>
  {/if}
</Modal>

<style>
  .tabs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 4px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    margin-bottom: 14px;
  }
  .tabs button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: 34px;
    border-radius: 9px;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-weight: 560;
    cursor: pointer;
  }
  .tabs button :global(svg) {
    width: 15px;
  }
  .tabs button.on {
    background: var(--raise);
    color: var(--text);
  }
  .clipname {
    margin-bottom: 14px;
    font-size: 13px;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-text);
    text-decoration: underline;
    cursor: pointer;
  }
  .qr-wrap {
    display: flex;
    gap: 18px;
    align-items: flex-start;
  }
  .qr {
    width: 200px;
    height: 200px;
    flex: none;
    border-radius: 14px;
    overflow: hidden;
    background: white;
    padding: 4px;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  ol {
    margin: 0;
    padding-left: 18px;
    color: var(--text-2);
    font-size: 13px;
    line-height: 1.6;
  }
  .small {
    font-size: 12px;
    margin: 0;
  }
  .url {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 9px;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--bg-2);
    color: var(--text-2);
    font-size: 12px;
    font-family: var(--mono);
    cursor: pointer;
    min-width: 0;
  }
  .url span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .url.big {
    font-size: 13px;
    padding: 9px 11px;
    color: var(--accent-text);
  }
  .notice {
    display: flex;
    gap: 10px;
    padding: 12px 14px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    font-size: 13px;
    color: var(--text-2);
    margin-bottom: 14px;
    line-height: 1.55;
  }
  .notice.warn {
    border-color: rgba(245, 158, 11, 0.35);
  }
  .notice :global(.icon) {
    margin-top: 2px;
    color: var(--accent-2);
  }
  .form {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
    margin-bottom: 16px;
  }
  .form label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--dim);
    font-weight: 560;
  }
  .form .full {
    grid-column: span 2;
  }
  .progress-box {
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: stretch;
  }
  .progress-box .btn {
    align-self: flex-start;
  }
  .bar {
    height: 8px;
    border-radius: 8px;
    background: var(--bg-2);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--grad);
    transition: width 300ms;
  }
</style>
