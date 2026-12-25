export function duration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}` : `${m}:${String(sec).padStart(2, "0")}`;
}

export function timecode(sec: number): string {
  const s = Math.max(0, sec);
  const m = Math.floor(s / 60);
  const r = s - m * 60;
  return `${m}:${r.toFixed(2).padStart(5, "0")}`;
}

export function bytes(n: number): string {
  if (!n) return "0 B";
  if (n >= 1e12) return (n / 1e12).toFixed(2) + " TB";
  if (n >= 1e9) return (n / 1e9).toFixed(n >= 1e10 ? 0 : 1) + " GB";
  if (n >= 1e6) return (n / 1e6).toFixed(0) + " MB";
  if (n >= 1e3) return (n / 1e3).toFixed(0) + " KB";
  return n + " B";
}

export function relative(ts: number): string {
  const d = Date.now() - ts;
  const m = Math.round(d / 60000);
  if (m < 1) return "just now";
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h}h ago`;
  const days = Math.round(h / 24);
  if (days < 7) return `${days}d ago`;
  return new Date(ts).toLocaleDateString([], { month: "short", day: "numeric", year: days > 300 ? "numeric" : undefined });
}

export function dateTime(ts: number): string {
  return new Date(ts).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}

export function secondsLabel(s: number): string {
  if (s < 60) return `${s}s`;
  if (s % 60 === 0) return `${s / 60} min`;
  return `${Math.floor(s / 60)}m ${s % 60}s`;
}

export function kindLabel(k: string): string {
  return { replay: "Clip", session: "Session", manual: "Recording", screenshot: "Screenshot", import: "Imported", export: "Export" }[k] ?? k;
}

/** Clips you haven't named are called after their file ("VALORANT 2026-12-25 19-36-56"). */
export function clipTitle(c: { title: string; game: string; created_at: number }): string {
  const m = c.title.match(/^(.*?)[ _-]*\d{4}-\d{2}-\d{2}[ _]\d{2}-\d{2}-\d{2}(?: \(\d+\))?( .+)?$/);
  if (!m) return c.title;
  return `${m[1] || c.game || "Clip"}${m[2] ?? ""}, ${new Date(c.created_at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`;
}
