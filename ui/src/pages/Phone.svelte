<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import Icon from "../components/Icon.svelte";
  import { glide } from "../lib/motion";

  interface Phone {
    on: boolean;
    url: string | null;
    qr: string | null;
    error: string | null;
    remote: { on: boolean; endpoint: string; connected: boolean; url: string | null; qr: string | null; error: string | null; command: string };
  }
  let where = $state<"home" | "away">("home");
  let endpoint = $state("");
  let editing = $state(false);
  let phone = $state<Phone | null>(null);
  let failed = $state("");
  let busy = $state(false);
  let confirmNew = $state(false);
  let device = $state<"iphone" | "android">("iphone");

  async function run(call: () => Promise<Phone>) {
    busy = true;
    confirmNew = false;
    failed = "";
    try {
      phone = await call();
      endpoint ||= phone.remote.endpoint;
    } catch (e) {
      failed = String((e as Error).message ?? e);
    }
    busy = false;
  }
  const load = () => run(() => api.get<Phone>("/api/phone"));
  const set = (body: { on: boolean; new_code?: boolean }) => run(() => api.post<Phone>("/api/phone", body));
  load();
  const setRemote = async (body: { on: boolean; new_code?: boolean; endpoint?: string }) => {
    await run(() => api.post<Phone>("/api/phone", { remote: true, ...body }));
    if (!failed) editing = false;
  };
  // The connection to the worker comes and goes on its own.
  $effect(() => {
    if (store.phoneTick) untrack(load);
  });
  const remote = $derived(phone?.remote);

  async function copy(text: string, done = "Link copied") {
    await api.post("/api/clipboard", { text });
    store.toast(done, "ok");
  }
  async function newCode() {
    await (where === "home" ? set : setRemote)({ on: true, new_code: true });
    if (!failed) store.toast("New code made. Phones you connected before need to scan again", "ok");
  }

  const guide = {
    iphone: [
      ["Join the same Wi-Fi (At home only)", "On your iPhone open Settings → Wi-Fi and pick the network your PC is on. A PC on a cable is fine, as long as it's the same router."],
      ["Scan the code", "Open the Camera app, point it at the code on this page and tap the yellow link that appears. It opens in Safari."],
      ["Put it on your home screen", "In Safari tap the Share button (the square with an arrow), scroll down, tap Add to Home Screen, then Add. Now it is one tap away and you don't need to scan again."],
      ["Watch your clips", "Tap a clip to play it and swipe up for the next one. Use the bar at the bottom for favorites, search and the theme. New clips are there every time you open it."],
      ["Save a clip to Photos", "Tap the yellow button. With Anywhere, the share sheet opens and you pick Save Video. On Wi-Fi it downloads: tap Safari's downloads button, open the clip, then Share → Save Video."],
    ],
    android: [
      ["Join the same Wi-Fi (At home only)", "On your phone open Settings → Wi-Fi and pick the network your PC is on. A PC on a cable is fine, as long as it's the same router."],
      ["Scan the code", "Open the Camera app or Google Lens, point it at the code on this page and tap the link that appears. It opens in your browser."],
      ["Put it on your home screen", "In Chrome tap the ⋮ menu, then Add to Home screen, then Add. Now it is one tap away and you don't need to scan again."],
      ["Watch your clips", "Tap a clip to play it and swipe up for the next one. Use the bar at the bottom for favorites, search and the theme. New clips are there every time you open it."],
      ["Save a clip to your phone", "Tap the yellow button. It lands in your Downloads folder and usually shows up in your gallery too, ready to post."],
    ],
  };
  const problems = [
    ["The page doesn't load", "Check that your PC is on and awake, Clutch is running, and your phone is on the same Wi-Fi. Mobile data and guest networks only work with Anywhere. Turn off any VPN on the phone."],
    ["Windows asked about the firewall", "Choose Allow. If you said no before, open Windows Security → Firewall & network protection → Allow an app through firewall, and tick Clutch."],
    ["It worked before, but not anymore", "Your router may have given your PC a new address. Scan the code on this page again and replace the icon on your home screen."],
    ["Can I use it away from home?", "Yes, with Anywhere at the top of this page. Your PC has to be on. While you're in a game it pauses, so it can't slow your match down."],
  ];
</script>

{#snippet code(qr: string, url: string, badge: string, text: string, warning: string, off: () => void)}
  <div class="qr">{@html qr}</div>
  <div class="side">
    <div class="row"><h2>Scan with your phone's camera</h2><span class="badge ok">{badge}</span></div>
    <p class="muted">{text}</p>
    <button class="url" title="Copy link" onclick={() => copy(url)}><span>{url}</span><Icon name="copy" size={13} /></button>
    <p class="faint small">{warning}</p>
    <div class="row">
      <button class="btn sm" onclick={off} disabled={busy}>Turn off</button>
      {#if confirmNew}
        <button class="btn sm danger" onclick={newCode} disabled={busy}>Disconnect all phones</button>
        <button class="btn sm ghost" onclick={() => (confirmNew = false)}>Cancel</button>
      {:else}
        <button class="btn sm ghost" onclick={() => (confirmNew = true)}>New code…</button>
      {/if}
    </div>
  </div>
{/snippet}

<div class="page">
  <div class="inner">
    <header>
      <h1>Clips on your phone</h1>
      <p class="muted">Watch, save and share everything you've recorded. Scan a code once and your phone stays connected.</p>
    </header>

    <section>
      <div class="seg big glide" use:glide={where}>
        <button class:on={where === "home"} aria-pressed={where === "home"} onclick={() => ((where = "home"), (confirmNew = false))}><Icon name="home" size={16} />At home{#if phone?.on}<i class="lamp"></i>{/if}</button>
        <button class:on={where === "away"} aria-pressed={where === "away"} onclick={() => ((where = "away"), (confirmNew = false))}><Icon name="globe" size={16} />Anywhere{#if remote?.connected}<i class="lamp"></i>{/if}</button>
      </div>
      {#key where}
        <div class="card connect">
          {#if failed}
            <div class="err"><Icon name="alert" size={16} /><span>{failed}</span></div>
            <button class="btn" onclick={load} disabled={busy}>Try again</button>
          {:else if !phone || !remote}
            <p class="muted">Loading…</p>
          {:else if where === "home"}
            {#if phone.on && phone.error}
              <div class="err"><Icon name="alert" size={16} /><span>{phone.error}</span></div>
              <button class="btn" onclick={load} disabled={busy}>Try again</button>
            {:else if phone.on && phone.qr}
              {@render code(phone.qr, phone.url!, "On", "Your phone has to be on the same Wi-Fi as this PC. Clips play in full quality and nothing goes over the internet.", "Anyone with this code who is on your Wi-Fi can watch your clips. They can't change or delete anything.", () => set({ on: false }))}
            {:else}
              <div class="side">
                <h2>On your Wi-Fi</h2>
                <p class="muted">The quickest way, with nothing to set up. It stays on until you turn it off here.</p>
                <div class="row"><button class="btn primary lg" onclick={() => set({ on: true })} disabled={busy}><Icon name="phone" />Turn on</button></div>
              </div>
            {/if}
          {:else if remote.on && !editing}
            {#if remote.connected && remote.qr}
              {@render code(remote.qr, remote.url!, "Connected", "Works on mobile data and any Wi-Fi, as long as this PC is on. Clips play in 720p so they don't stutter, and saving one gives you the original.", "Anyone with this link can watch your clips, so don't post it. They can't change or delete anything.", () => setRemote({ on: false }))}
            {:else}
              <div class="side">
                <h2>{remote.error ? "Not connected" : "Connecting…"}</h2>
                <p class={remote.error ? "bad" : "muted"}>{remote.error ? remote.error[0].toUpperCase() + remote.error.slice(1) + ". Clutch keeps trying." : "Reaching your worker."}</p>
                <div class="row"><button class="btn sm" onclick={() => (editing = true)}>Show setup</button><button class="btn sm ghost" onclick={() => setRemote({ on: false })} disabled={busy}>Turn off</button></div>
              </div>
            {/if}
          {:else}
            <div class="side">
              <h2>Open your clips from anywhere</h2>
              <p class="muted">This uses a small relay on your own free Cloudflare account. It needs no card and stores nothing: clips stream from this PC, through it, to your phone.</p>
              <ol class="setup">
                <li><span class="num">1</span><div><b>Put the relay on Cloudflare</b><p>Get <button class="link-btn" onclick={() => api.post("/api/open-path", { which: "phone-guide" })}>cloud/phone from GitHub</button>, open a terminal in that folder and run <code>npm install</code>, <code>npx wrangler login</code>, then:</p>
                  <button class="url" title="Copy command" onclick={() => copy(remote!.command, "Command copied")}><span>{remote.command}</span><Icon name="copy" size={13} /></button></div></li>
                <li><span class="num">2</span><div><b>Paste the address it prints</b>
                  <form class="row" onsubmit={(e) => { e.preventDefault(); setRemote({ on: true, endpoint }); }}>
                    <input type="text" aria-label="Worker address" placeholder="https://clutch-phone.you.workers.dev" bind:value={endpoint} />
                    <button class="btn primary" disabled={busy || !endpoint.trim()}>Connect</button>
                  </form></div></li>
              </ol>
            </div>
          {/if}
        </div>
      {/key}
    </section>

    <section>
      <div class="row head">
        <h2>How to set it up</h2>
        <div class="seg glide" style="--glide-bg:var(--accent);--glide-r:8px" use:glide={device}>
          <button class:on={device === "iphone"} aria-pressed={device === "iphone"} onclick={() => (device = "iphone")}>iPhone</button>
          <button class:on={device === "android"} aria-pressed={device === "android"} onclick={() => (device = "android")}>Android</button>
        </div>
      </div>
      <ol>
        {#each guide[device] as [title, text], i}
          <li><span class="num">{i + 1}</span><div><b>{title}</b><p>{text}</p></div></li>
        {/each}
      </ol>
    </section>

    <section>
      <h2 class="head">If something doesn't work</h2>
      <dl>
        {#each problems as [title, text]}<div><dt>{title}</dt><dd>{text}</dd></div>{/each}
      </dl>
    </section>
  </div>
</div>

<style>
  .page { height: 100%; overflow-y: auto; }
  .inner { max-width: 820px; margin: 0 auto; padding: 28px 32px 110px; display: flex; flex-direction: column; gap: 32px; }
  p { margin: 0; line-height: 1.55; }
  header { display: flex; flex-direction: column; gap: 6px; }
  .small { font-size: 12.5px; }
  .connect { display: flex; align-items: center; gap: 26px; padding: 22px; flex-wrap: wrap; }
  .qr { width: 220px; height: 220px; flex: none; padding: 6px; border-radius: 12px; background: #fff; }
  .qr :global(svg) { width: 100%; height: 100%; display: block; }
  .side { flex: 1 1 300px; min-width: 0; display: flex; flex-direction: column; gap: 12px; }
  .url { display: flex; align-items: center; gap: 8px; min-width: 0; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--bg-2); color: var(--accent-text); font: 12px var(--mono); cursor: pointer; text-align: left; }
  .url span { min-width: 0; overflow-wrap: anywhere; user-select: text; }
  .err { display: flex; flex: 1; gap: 10px; align-items: center; color: var(--danger-text); }
  .bad { color: var(--danger-text); }
  .big { width: fit-content; margin-bottom: 14px; padding: 4px; border-radius: 14px; --glide-r: 11px; --glide-bg: var(--raise-2); }
  .big button { display: flex; align-items: center; gap: 8px; height: 38px; padding: 0 18px; }
  .seg.big button.on { color: var(--text); }
  .lamp { width: 7px; height: 7px; border-radius: 50%; background: var(--ok); }
  .connect { animation: fade-up 420ms var(--ease) both; }
  .setup { margin-top: 6px; }
  .setup li > div { flex: 1; min-width: 0; }
  .setup .url, .setup form { width: 100%; margin-top: 10px; }
  .setup form input { flex: 1; }
  code { font: 12.5px var(--mono); padding: 1px 5px; border-radius: 5px; background: var(--raise); }
  .head { margin-bottom: 14px; }
  .row.head { justify-content: space-between; }
  .seg { display: flex; padding: 3px; border-radius: 10px; background: var(--panel); }
  .seg button { height: 32px; padding: 0 16px; border: 0; border-radius: 8px; background: none; color: var(--text-2); font-weight: 600; cursor: pointer; transition: color var(--t); }
  .seg button.on { color: var(--accent-ink); }
  ol { list-style: none; margin: 0; padding: 0; }
  li { display: flex; gap: 16px; padding: 16px 0; border-bottom: 1px solid var(--line); }
  li:last-child { border-bottom: 0; }
  .num { flex: none; display: grid; place-items: center; width: 30px; height: 30px; border-radius: 50%; background: var(--accent); color: var(--accent-ink); font-weight: 750; }
  li b { font-size: 15px; }
  li p, dd { color: var(--text-2); margin-top: 3px; }
  dl { margin: 0; display: grid; grid-template-columns: 1fr 1fr; gap: 20px 28px; }
  dt { font-weight: 650; }
  dd { margin: 3px 0 0; line-height: 1.55; }
  @media (max-width: 900px) { dl { grid-template-columns: 1fr; } }
</style>
