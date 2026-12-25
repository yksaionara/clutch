<script lang="ts">
  import { api } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import Icon from "../components/Icon.svelte";

  interface Phone {
    on: boolean;
    url: string | null;
    qr: string | null;
    error: string | null;
  }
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
    } catch (e) {
      failed = String((e as Error).message ?? e);
    }
    busy = false;
  }
  const load = () => run(() => api.get<Phone>("/api/phone"));
  const set = (body: { on: boolean; new_code?: boolean }) => run(() => api.post<Phone>("/api/phone", body));
  load();

  async function copy() {
    await api.post("/api/clipboard", { text: phone!.url });
    store.toast("Link copied", "ok");
  }
  async function newCode() {
    await set({ on: true, new_code: true });
    if (!failed) store.toast("New code made. Phones you connected before need to scan again", "ok");
  }
  const error = $derived(failed || (phone?.on && phone.error) || "");

  const guide = {
    iphone: [
      ["Join the same Wi-Fi", "On your iPhone open Settings → Wi-Fi and pick the network your PC is on. A PC on a cable is fine, as long as it's the same router."],
      ["Scan the code", "Open the Camera app, point it at the code on this page and tap the yellow link that appears. It opens in Safari."],
      ["Put it on your home screen", "In Safari tap the Share button (the square with an arrow), scroll down, tap Add to Home Screen, then Add. Now it is one tap away and you don't need to scan again."],
      ["Watch your clips", "Tap a clip to play it. Use the arrows to go to the next one, search at the top, or tap a game to see only its clips. New clips are there every time you open it."],
      ["Save a clip to Photos", "Tap Download under the clip. Then tap Safari's downloads button, open the clip, and tap Share → Save Video. From Photos you can post it to TikTok, Snapchat or Instagram."],
    ],
    android: [
      ["Join the same Wi-Fi", "On your phone open Settings → Wi-Fi and pick the network your PC is on. A PC on a cable is fine, as long as it's the same router."],
      ["Scan the code", "Open the Camera app or Google Lens, point it at the code on this page and tap the link that appears. It opens in your browser."],
      ["Put it on your home screen", "In Chrome tap the ⋮ menu, then Add to Home screen, then Add. Now it is one tap away and you don't need to scan again."],
      ["Watch your clips", "Tap a clip to play it. Use the arrows to go to the next one, search at the top, or tap a game to see only its clips. New clips are there every time you open it."],
      ["Save a clip to your phone", "Tap Download under the clip. It lands in your Downloads folder and usually shows up in your gallery too, ready to post."],
    ],
  };
  const problems = [
    ["The page doesn't load", "Check that your PC is on and awake, Clutch is running, and your phone is on the same Wi-Fi, not mobile data or a guest network. Turn off any VPN on the phone."],
    ["Windows asked about the firewall", "Choose Allow. If you said no before, open Windows Security → Firewall & network protection → Allow an app through firewall, and tick Clutch."],
    ["It worked before, but not anymore", "Your router may have given your PC a new address. Scan the code on this page again and replace the icon on your home screen."],
    ["Can I use it away from home?", "No, it only works on your home Wi-Fi. Download the clips you want before you leave, or set up share links in Settings → Uploads."],
  ];
</script>

<div class="page">
  <div class="inner">
    <header>
      <h1>Clips on your phone</h1>
      <p class="muted">Watch and download all your clips, recordings and screenshots on your phone. Scan once and it stays connected. Nothing is uploaded: it goes straight from this PC over your Wi-Fi.</p>
    </header>

    <section class="card connect">
      {#if error}
        <div class="err"><Icon name="alert" size={16} /><span>{error}</span></div>
        <button class="btn" onclick={load} disabled={busy}>Try again</button>
      {:else if phone?.on && phone.qr}
        <div class="qr">{@html phone.qr}</div>
        <div class="side">
          <div class="row"><h2>Scan this with your phone's camera</h2><span class="badge ok">On</span></div>
          <p class="muted">Your phone has to be on the same Wi-Fi as this PC. No camera? Type this address into your phone's browser:</p>
          <button class="url" title="Copy link" onclick={copy}><span>{phone.url}</span><Icon name="copy" size={13} /></button>
          <p class="faint small">Anyone with this code who is on your Wi-Fi can watch your clips. They can't change or delete anything.</p>
          <div class="row">
            <button class="btn sm" onclick={() => set({ on: false })} disabled={busy}>Turn off</button>
            {#if confirmNew}
              <button class="btn sm danger" onclick={newCode} disabled={busy}>Disconnect all phones</button>
              <button class="btn sm ghost" onclick={() => (confirmNew = false)}>Cancel</button>
            {:else}
              <button class="btn sm ghost" onclick={() => (confirmNew = true)}>New code…</button>
            {/if}
          </div>
        </div>
      {:else if phone}
        <div class="side">
          <h2>Turn it on to get your code</h2>
          <p class="muted">It stays on until you turn it off here.</p>
          <div class="row"><button class="btn primary lg" onclick={() => set({ on: true })} disabled={busy}><Icon name="phone" />Turn on</button></div>
        </div>
      {:else}
        <p class="muted">Loading…</p>
      {/if}
    </section>

    <section>
      <div class="row head">
        <h2>How to set it up</h2>
        <div class="seg">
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
  .inner { max-width: 820px; margin: 0 auto; padding: 28px 32px 56px; display: flex; flex-direction: column; gap: 32px; }
  p { margin: 0; line-height: 1.55; }
  header { display: flex; flex-direction: column; gap: 6px; }
  .small { font-size: 12.5px; }
  .connect { display: flex; align-items: center; gap: 26px; padding: 22px; flex-wrap: wrap; }
  .qr { width: 220px; height: 220px; flex: none; padding: 6px; border-radius: 12px; background: #fff; }
  .qr :global(svg) { width: 100%; height: 100%; display: block; }
  .side { flex: 1 1 300px; min-width: 0; display: flex; flex-direction: column; gap: 12px; }
  .url { display: flex; align-items: center; gap: 8px; min-width: 0; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--bg-2); color: var(--accent); font: 12px var(--mono); cursor: pointer; text-align: left; }
  .url span { min-width: 0; overflow-wrap: anywhere; user-select: text; }
  .err { display: flex; flex: 1; gap: 10px; align-items: center; color: #fca5a5; }
  .head { margin-bottom: 14px; }
  .row.head { justify-content: space-between; }
  .seg { display: flex; padding: 3px; border-radius: 10px; background: var(--panel); }
  .seg button { height: 32px; padding: 0 16px; border: 0; border-radius: 8px; background: transparent; color: var(--text-2); font-weight: 600; cursor: pointer; }
  .seg button.on { background: var(--accent); color: var(--accent-ink); }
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
