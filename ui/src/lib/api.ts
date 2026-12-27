// Typed client for the Clutch recorder's local API (http://127.0.0.1, token-authenticated).
import { invoke } from "@tauri-apps/api/core";

export interface Clip {
  id: string;
  path: string;
  kind: "replay" | "session" | "manual" | "screenshot" | "import" | "export";
  title: string;
  description: string;
  game: string;
  created_at: number;
  duration_ms: number;
  size: number;
  width: number;
  height: number;
  fps: number;
  codec: string;
  tracks: string[];
  favorite: boolean;
  tags: string[];
  bookmarks: number[];
  share_url: string | null;
  share_id: string | null;
  share_visibility: string | null;
  share_expires: number | null;
  parent_id: string | null;
  exists: boolean;
}

export interface AudioSource {
  id: string;
  name: string;
  kind: { type: "system" } | { type: "system_except"; exe: string } | { type: "app"; exe: string } | { type: "game" } | { type: "microphone"; device_id: string | null };
  enabled: boolean;
  track: number;
  volume: number;
  muted: boolean;
  noise_suppression: boolean;
  /** Microphones: the "Clear voice" processing. On unless set to false. */
  enhance?: boolean;
}

export type AudioMode = "apps" | "game" | "all" | "custom";

export interface Stem {
  index: number;
  title: string;
  url: string;
}

export interface MicDevice {
  id: string;
  name: string;
  default: boolean;
  communications: boolean;
  kind: "microphone" | "webcam" | "virtual" | "other";
  recommended: boolean;
}

export interface SourceStatus {
  id: string;
  name: string;
  state: string;
  detail: string;
  pid: number | null;
  peak: number;
  track: number;
  volume: number;
  muted: boolean;
}

export interface Status {
  version: string;
  uptime_s: number;
  memory: { working_set: number; private: number };
  state: {
    game: { exe: string; name: string; known: boolean; pid: number } | null;
    paused: boolean;
    recorder_error: string | null;
    recording_kind: string | null;
    recording_game: string | null;
    saving: boolean;
    last_clip_id: string | null;
    low_disk: boolean;
    capture_blocked: string | null;
  };
  recorder: null | {
    info: { encoder: string; hardware: boolean; codec: string; width: number; height: number; fps: number; target: string; gpu: string; audio_tracks: string[] };
    stats: {
      frames_encoded: number;
      frames_dropped: number;
      frames_repeated: number;
      frames_captured: number;
      buffer_bytes: number;
      buffer_secs: number;
      recording_path: string | null;
      recording_secs: number;
      recording_bytes: number;
      target_lost: boolean;
      last_error: string | null;
      audio: SourceStatus[];
    };
  };
  replay: { enabled: boolean; seconds: number; mode: string };
  competitive_mode: boolean;
  autoclip: boolean;
  hotkeys: Hotkeys;
  hotkey_errors: string[];
  update: UpdateInfo | null;
  disk: { free: number; total: number } | null;
  clips_dir: string;
  lan: { ip: string; port: number; active_shares: number } | null;
  os_build: number;
  process_loopback: boolean;
}

export interface Hotkeys {
  save_replay: string;
  extra_replays: { key: string; seconds: number }[];
  toggle_recording: string;
  screenshot: string;
  bookmark: string;
  push_to_talk: string;
}

export interface UpdateInfo {
  current: string;
  latest: string;
  available: boolean;
  notes: string;
  page: string;
  size: number;
}

export interface VideoConfig {
  codec: "h264" | "hevc" | "av1";
  backend: "auto" | "nvenc" | "amf" | "qsv" | "mf" | "software";
  fps: number;
  resolution: string;
  bitrate_kbps: number;
  rate_control: "vbr" | "cbr" | "cqp";
  cq: number;
  speed: "fastest" | "fast" | "balanced" | "quality" | "best";
  keyint_sec: number;
  cursor: boolean;
}

export interface GameProfile {
  exe: string;
  name: string;
  auto_record: boolean;
  preset: string;
  capture_mode: "monitor" | "game_window" | null;
  replay_seconds: number | null;
  enabled: boolean;
}

export interface Appearance {
  theme: string;
  bg: string;
  accent: string;
  animations: boolean;
}

export interface Settings {
  appearance: Appearance;
  start_with_windows: boolean;
  replay_enabled: boolean;
  replay_mode: "always" | "games_only";
  replay_seconds: number;
  replay_in_memory: boolean;
  buffer_dir: string | null;
  preset: string;
  video: VideoConfig;
  audio: { mode: AudioMode; sources: AudioSource[]; tracks: string[]; separate_tracks: boolean; bitrate_kbps: number; push_to_talk: boolean };
  capture_mode: "monitor" | "game_window";
  monitor: string | null;
  detect_unknown_fullscreen: boolean;
  auto_record_sessions: boolean;
  hotkeys: Hotkeys;
  notify_overlay: boolean;
  notify_sound: boolean;
  notify_toast: boolean;
  clip_sound: string;
  sound_volume: number;
  clips_dir: string;
  organize_by_game: boolean;
  auto_cleanup: boolean;
  max_storage_gb: number;
  delete_after_days: number;
  low_disk_warning_gb: number;
  competitive_mode: boolean;
  game_profiles: GameProfile[];
  cloud: { enabled: boolean; endpoint: string; has_token?: boolean; token?: string; default_visibility: string; default_expiry_days: number; upload_while_gaming: boolean };
  lan_port: number;
  phone_access: boolean;
  autoclip: { enabled: boolean; cs2: boolean; league: boolean; seconds: number };
  valorant_matches: boolean;
  voice_clip: boolean;
  voice_phrase: string;
}

export interface Job {
  id: string;
  kind: "export" | "upload" | "combine";
  clip_id: string;
  title: string;
  state: "queued" | "running" | "paused" | "done" | "failed" | "cancelled";
  progress: number;
  message: string;
  result: any;
  created_at: number;
}

export interface Monitor {
  device: string;
  name: string;
  width: number;
  height: number;
  refresh_hz: number;
  primary: boolean;
}

export interface AudioApp {
  exe: string;
  name: string;
  pids: number[];
  active: boolean;
  peak: number;
}

let base = "";
let token = "";
export let initialPage: string | null = null;

export async function connect(): Promise<void> {
  const c = await invoke<{ api: string; token: string; page: string | null }>("connection");
  base = c.api;
  token = c.token;
  initialPage = c.page;
}

/** `clip.size` is part of the address so a clip whose audio was changed isn't read from cache. */
export function mediaUrl(clip: Pick<Clip, "id" | "size">): string {
  return `${base}/media/${clip.id}?t=${token}&v=${clip.size}`;
}
export function thumbUrl(id: string, bust = 0): string {
  return `${base}/api/clips/${id}/thumb?t=${token}${bust ? `&v=${bust}` : ""}`;
}
export function absUrl(path: string): string {
  return `${base}${path}${path.includes("?") ? "&" : "?"}t=${token}`;
}

export class ApiError extends Error {}

async function request<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const res = await fetch(base + path, {
    method,
    headers: { Authorization: `Bearer ${token}`, ...(body !== undefined ? { "Content-Type": "application/json" } : {}) },
    body: body !== undefined ? JSON.stringify(body) : undefined,
    signal,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(data?.error ?? `Request failed (${res.status})`);
  return data as T;
}

export const api = {
  get: <T>(p: string, signal?: AbortSignal) => request<T>("GET", p, undefined, signal),
  post: <T = any>(p: string, b: unknown = {}) => request<T>("POST", p, b),
  put: <T = any>(p: string, b: unknown) => request<T>("PUT", p, b),
  patch: <T = any>(p: string, b: unknown) => request<T>("PATCH", p, b),
  del: <T = any>(p: string) => request<T>("DELETE", p),
};
