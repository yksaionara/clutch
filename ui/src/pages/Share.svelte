<script lang="ts">
  import { onMount } from "svelte";
  import { api, thumbUrl, type Clip, type Job } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { relative, bytes } from "../lib/format";
  import Icon from "../components/Icon.svelte";

  let shared = $state<Clip[]>([]);
  let libQr = $state<{ url: string; qr: string } | null>(null);
  let libErr = $state("");

  async function load() {
    const all = await api.get<Clip[]>("/api/clips?limit=1000");
    shared = all.filter((c) => c.share_url);
    await store.refreshJobs();
  }
  onMount(load);
  $effect(() => {
    void store.libraryTick;
    load();
  });

  async function phoneLibrary() {
    libErr = "";
    try {
      libQr = await api.post("/api/share/lan/library");
    } catch (e) {
      libErr = String((e as Error).message);
    }
  }

  async function stopLan() {
    await api.del("/api/share/lan");
    libQr = null;
    store.refreshStatus();
    store.toast("Phone transfer stopped", "ok");
  }

  async function copy(text: string) {
    await api.post("/api/clipboard", { text });
    store.toast("Link copied", "ok");
  }

  async function revoke(c: Clip) {
    try {
      await api.del(`/api/share/cloud/${c.id}`);
      store.toast("Link revoked", "ok");
      load();
    } catch (e) {
      store.toast(String((e as Error).message), "error");
    }
  }

  const active = $derived(store.jobs.filter((j) => ["queued", "running", "paused"].includes(j.state)));
  const finished = $derived(store.jobs.filter((j) => !["queued", "running", "paused"].includes(j.state)));
  const cloudReady = $derived(!!store.settings?.cloud.enabled && !!store.settings?.cloud.endpoint);
</script>

<div class="page">
  <header><h1>Share</h1></header>
  <div class="scroll">
    <div class="cols">
      <section class="card pad phone">
        <div class="row"><span class="ic"><Icon name="phone" size={18} /></span><h2>Phone library</h2></div>
        <p class="muted">Browse, watch and download all your clips on your phone over Wi-Fi. Nothing is uploaded, and it works without an account.</p>
        {#if libQr}
          <div class="qr-row">
            <div class="qr">{@html libQr.qr}</div>
            <div class="col">
              <b>Scan with your phone camera</b>
              <span class="muted small">Same Wi-Fi as this PC. The session ends after an hour without use.</span>
              <button class="url" onclick={() => copy(libQr!.url)}>{libQr.url}</button>
              <button class="btn sm" onclick={stopLan}>Stop sharing</button>
            </div>
          </div>
        {:else}
          {#if libErr}<div class="err">{libErr}</div>{/if}
          <button class="btn primary" onclick={phoneLibrary}><Icon name="phone" />Open on my phone</button>
          {#if store.status?.lan}<div class="muted small">Phone transfer is active ({store.status.lan.active_shares} share{store.status.lan.active_shares === 1 ? "" : "s"}). <button class="link" onclick={stopLan}>Stop</button></div>{/if}
        {/if}
      </section>

      <section class="card pad">
        <div class="row"><span class="ic"><Icon name="globe" size={18} /></span><h2>Cloud links</h2>{#if cloudReady}<span class="badge ok">Connected</span>{:else}<span class="badge">Not set up</span>{/if}</div>
        <p class="muted">Shareable links that play in any browser, for Discord or anywhere online. They're hosted on your own Cloudflare R2 storage, never on our servers.</p>
        {#if !cloudReady}
          <button class="btn" onclick={() => { store.settingsTab = "sharing"; store.go("settings"); }}>Set up cloud links</button>
        {:else}
          <div class="muted small">Create a link from any clip with <b>Share link</b>.</div>
        {/if}
      </section>
    </div>

    <section>
      <h3 class="section-title">Active jobs</h3>
      {#if active.length === 0}<div class="faint small pad0">Nothing running.</div>{/if}
      {#each active as j (j.id)}
        <div class="job card">
          <Icon name={j.kind === "upload" ? "upload" : "download"} />
          <div class="job-main">
            <div class="row"><b class="ell">{j.title}</b><span class="badge">{j.kind === "upload" ? "Upload" : "Export"}</span>{#if j.state === "paused"}<span class="badge warn">Paused</span>{/if}<div class="spacer"></div><span class="tabular muted">{Math.round(j.progress * 100)}%</span></div>
            <div class="bar"><div style="width:{j.progress * 100}%"></div></div>
            <div class="muted small">{j.message}</div>
          </div>
          <button class="btn sm" onclick={() => api.del(`/api/jobs/${j.id}`)}>Cancel</button>
        </div>
      {/each}
    </section>

    {#if shared.length}
      <section>
        <h3 class="section-title">Shared links</h3>
        {#each shared as c (c.id)}
          <div class="job card">
            <img src={thumbUrl(c.id)} alt="" />
            <div class="job-main">
              <div class="row"><b class="ell">{c.title}</b><span class="badge accent">{c.share_visibility ?? "unlisted"}</span>{#if c.share_expires}<span class="badge">expires {new Date(c.share_expires).toLocaleDateString()}</span>{/if}</div>
              <button class="url" onclick={() => copy(c.share_url!)}>{c.share_url}</button>
            </div>
            <button class="btn sm" onclick={() => copy(c.share_url!)}><Icon name="copy" />Copy</button>
            <button class="btn sm danger" onclick={() => revoke(c)}>Revoke</button>
          </div>
        {/each}
      </section>
    {/if}

    {#if finished.length}
      <section>
        <div class="row"><h3 class="section-title" style="margin:0">Recent jobs</h3><div class="spacer"></div><button class="btn sm ghost" onclick={async () => { await api.post("/api/jobs/clear"); store.refreshJobs(); }}>Clear</button></div>
        {#each finished as j (j.id)}
          <div class="job card slim">
            <Icon name={j.state === "done" ? "check" : "alert"} />
            <b class="ell">{j.title}</b>
            <span class="muted small">{j.kind} · {j.state}{j.message ? ` — ${j.message}` : ""} · {relative(j.created_at)}</span>
            <div class="spacer"></div>
            {#if j.state === "done" && j.result?.url}<button class="btn sm" onclick={() => copy(j.result.url)}><Icon name="copy" />Copy link</button>{/if}
            {#if j.state === "done" && j.result?.clip_id}<button class="btn sm" onclick={() => api.post(`/api/clips/${j.result.clip_id}/reveal`)}><Icon name="folder" />Show</button>{/if}
          </div>
        {/each}
      </section>
    {/if}
  </div>
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  header {
    padding: 22px 28px 12px;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 4px 28px 28px;
    display: flex;
    flex-direction: column;
    gap: 22px;
  }
  .cols {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 18px;
  }
  .pad {
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    align-items: flex-start;
  }
  .phone {
    background: linear-gradient(135deg, rgba(6, 182, 212, 0.08), transparent 60%), var(--panel);
  }
  .ic {
    width: 34px;
    height: 34px;
    border-radius: 10px;
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: #cbb8ff;
  }
  p {
    margin: 0;
    line-height: 1.6;
  }
  .small {
    font-size: 12.5px;
  }
  .pad0 {
    padding: 4px 2px;
  }
  .qr-row {
    display: flex;
    gap: 16px;
    align-items: flex-start;
  }
  .qr {
    width: 170px;
    height: 170px;
    flex: none;
    background: white;
    border-radius: 12px;
    padding: 4px;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
  }
  .url {
    border: 1px solid var(--line);
    background: var(--bg-2);
    border-radius: 8px;
    padding: 5px 9px;
    font-family: var(--mono);
    font-size: 12px;
    color: #67e8f9;
    cursor: pointer;
    text-align: left;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .link {
    border: 0;
    background: none;
    color: #c4b5fd;
    cursor: pointer;
    padding: 0;
    text-decoration: underline;
  }
  .err {
    color: #fca5a5;
    font-size: 12.5px;
  }
  .job {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 14px;
    margin-bottom: 8px;
  }
  .job img {
    width: 96px;
    aspect-ratio: 16/9;
    object-fit: cover;
    border-radius: 8px;
  }
  .job.slim {
    padding: 9px 14px;
  }
  .job-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 380px;
  }
  .bar {
    height: 6px;
    border-radius: 6px;
    background: var(--bg-2);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--grad);
    transition: width 300ms;
  }
</style>
