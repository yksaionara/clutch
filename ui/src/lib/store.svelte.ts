import { api, type Clip, type Job, type Settings, type Status } from "./api";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { applyTheme } from "./theme";
import { morph } from "./motion";

export type Page = "library" | "record" | "editor" | "share" | "phone" | "settings";

/** Left to right in the top bar; pages slide in from the side they are on. */
const ORDER: Page[] = ["library", "record", "editor", "share", "phone", "settings"];

export interface Toast {
  id: number;
  text: string;
  kind: "info" | "ok" | "error";
}

class Store {
  page = $state<Page>("library");
  /** Back/forward history like a browser (top-left arrows). */
  history = $state<Page[]>([]);
  future = $state<Page[]>([]);
  librarySearch = $state("");
  status = $state<Status | null>(null);
  settings = $state<Settings | null>(null);
  libraryResults = $state.raw<Clip[]>([]);
  jobs = $state<Job[]>([]);
  openClip = $state<Clip | null>(null);
  editorClip = $state<Clip | null>(null);
  editorVertical = $state(false);
  shareClip = $state<Clip | null>(null);
  shareMode = $state<"phone" | "link">("phone");
  toasts = $state<Toast[]>([]);
  connected = $state(false);
  fatal = $state<string | null>(null);
  libraryTick = $state(0);
  /** Goes up when match details of clips may have arrived. */
  matchTick = $state(0);
  settingsTab = $state("hotkeys");
  updateOpen = $state(false);
  /** Goes up when the phone relay connects or drops. */
  phoneTick = $state(0);
  /** The library is picking several clips; its bar takes the dock's place. */
  selecting = $state(false);

  private toastId = 0;
  private lastEvent = 0;
  private pollTimer: number | undefined;

  toast(text: string, kind: Toast["kind"] = "info") {
    const id = ++this.toastId;
    this.toasts.push({ id, text, kind });
    setTimeout(() => (this.toasts = this.toasts.filter((t) => t.id !== id)), kind === "error" ? 6000 : 3200);
  }

  async refreshStatus() {
    try {
      this.status = await api.get<Status>("/api/status");
      this.connected = true;
      this.applyMotion();
    } catch {
      this.connected = false;
    }
  }

  async refreshSettings() {
    this.settings = await api.get<Settings>("/api/settings");
    applyTheme(this.settings.appearance);
    localStorage.setItem("clutch.look", JSON.stringify(this.settings.appearance));
    this.applyMotion();
  }

  /** Competitive mode only needs the graphics card to itself while a game is running. */
  get inMatch() {
    return !!this.status?.competitive_mode && !!this.status.state.game;
  }
  private applyMotion() {
    document.body.classList.toggle("reduced", this.inMatch || this.settings?.appearance.animations === false);
  }

  /** Changes the look right away, spreading from the point you clicked, then saves it. */
  setLook(patch: Partial<Settings["appearance"]>, from?: MouseEvent) {
    const look = { ...this.settings!.appearance, ...patch };
    const change = () => {
      this.settings!.appearance = look;
      applyTheme(look);
    };
    if (from?.clientX) {
      const root = document.documentElement.style;
      root.setProperty("--x", from.clientX + "px");
      root.setProperty("--y", from.clientY + "px");
      morph("theme", change);
    } else change();
    return this.saveSettings({ appearance: look }, true);
  }

  async refreshJobs() {
    this.jobs = await api.get<Job[]>("/api/jobs");
  }

  /** Saves a partial settings object (deep-merged by the service). */
  async saveSettings(patch: Partial<Settings> | Record<string, unknown>, quiet = false) {
    try {
      await api.put("/api/settings", patch);
      await this.refreshSettings();
      if (!quiet) this.toast("Settings saved", "ok");
      setTimeout(() => this.refreshStatus(), 600);
    } catch (e) {
      this.toast(String((e as Error).message ?? e), "error");
    }
  }

  private turnTo(page: Page, change: () => void) {
    morph(ORDER.indexOf(page) >= ORDER.indexOf(this.page) ? "page-next" : "page-back", () => {
      change();
      this.page = page;
    });
    this.schedulePoll();
  }

  go(page: Page) {
    if (page === this.page) return;
    this.turnTo(page, () => {
      this.history.push(this.page);
      if (this.history.length > 50) this.history.shift();
      this.future = [];
    });
  }

  back() {
    const prev = this.history.at(-1);
    if (prev) this.turnTo(prev, () => { this.history.pop(); this.future.push(this.page); });
  }

  forward() {
    const next = this.future.at(-1);
    if (next) this.turnTo(next, () => { this.future.pop(); this.history.push(this.page); });
  }

  /** Opens a clip in the viewer; `from` is the thumbnail it grows out of. */
  view(clip: Clip, from?: HTMLElement | null) {
    if (from) from.style.viewTransitionName = "clip";
    morph("clip", () => {
      if (from) from.style.viewTransitionName = "";
      this.openClip = clip;
    });
  }
  closeClip() {
    const id = this.openClip?.id;
    let to: HTMLElement | null = null;
    morph("clip", () => {
      this.openClip = null;
      to = document.querySelector<HTMLElement>(`[data-clip="${id}"]`);
      if (to) to.style.viewTransitionName = "clip";
    }, () => {
      if (to) to.style.viewTransitionName = "";
    });
  }

  openSettings(tab: string) {
    this.settingsTab = tab;
    this.go("settings");
  }

  /** "This isn't a game": Clutch stops now and ignores the app from here on. */
  async ignoreGame(exe: string, name: string) {
    const others = this.settings!.game_profiles.filter((p) => p.exe.toLowerCase() !== exe.toLowerCase());
    await this.saveSettings({ game_profiles: [...others, { exe, name, auto_record: false, preset: "", capture_mode: null, replay_seconds: null, enabled: false }] }, true);
    this.toast(`${name} won't be treated as a game anymore`, "ok");
  }

  openEditor(clip: Clip, vertical = false) {
    this.editorClip = clip;
    this.editorVertical = vertical;
    if (this.page === "editor") this.openClip = null;
    else this.turnTo("editor", () => {
      this.openClip = null;
      this.history.push(this.page);
      this.future = [];
    });
  }

  openShare(clip: Clip, mode: "phone" | "link") {
    this.shareClip = clip;
    this.shareMode = mode;
  }

  /** Status polling: 400 ms on the Record page, 5 s elsewhere, paused while minimized. */
  schedulePoll() {
    clearTimeout(this.pollTimer);
    if (document.hidden) return;
    // Pages with live level meters refresh quickly.
    const meters = this.page === "record" || (this.page === "settings" && this.settingsTab === "audio");
    const interval = meters && !this.openClip ? 400 : 5000;
    this.pollTimer = window.setTimeout(async () => {
      await this.refreshStatus();
      this.schedulePoll();
    }, interval);
  }

  async eventLoop() {
    for (;;) {
      try {
        const r = await api.get<{ latest: number; events: { id: number; type: string; data: any }[] }>(`/api/events?since=${this.lastEvent}`);
        if (this.lastEvent === 0) {
          this.lastEvent = r.latest;
          continue;
        }
        for (const e of r.events) {
          this.lastEvent = Math.max(this.lastEvent, e.id);
          this.handleEvent(e.type, e.data);
        }
        this.connected = true;
      } catch {
        this.connected = false;
        await new Promise((res) => setTimeout(res, 2000));
      }
    }
  }

  private handleEvent(type: string, data: any) {
    switch (type) {
      case "clip_saved":
      case "clip_updated":
      case "clip_deleted":
      case "clips_changed":
        this.libraryTick++;
        if (type === "clip_saved") this.refreshStatus();
        break;
      case "clip_matches":
        this.matchTick++;
        break;
      case "phone":
        this.phoneTick++;
        break;
      case "status":
      case "game":
      case "update":
        this.refreshStatus();
        break;
      case "settings":
        this.refreshSettings();
        this.matchTick++;
        break;
      case "jobs":
        this.refreshJobs();
        break;
      case "focus": {
        const w = getCurrentWindow();
        w.unminimize().then(() => w.show()).then(() => w.setFocus());
        if (data?.page) this.go(data.page);
        break;
      }
    }
  }
}

export const store = new Store();

// The last look, so the first frame already has it.
try {
  const look = JSON.parse(localStorage.getItem("clutch.look") ?? "null");
  if (look) applyTheme(look);
} catch {}

document.addEventListener("visibilitychange", () => {
  if (!document.hidden) store.refreshStatus();
  store.schedulePoll();
});
