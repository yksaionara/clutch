// Themes. A theme is only a background and an accent; every other colour in app.css is mixed from
// them, so any pair works, light or dark. phone.html has a copy of `palette`.
export interface Theme {
  id: string;
  name: string;
  bg: string;
  accent: string;
}

export const THEMES: Theme[] = [
  { id: "black", name: "Black", bg: "#000000", accent: "#ffb239" },
  { id: "white", name: "White", bg: "#ffffff", accent: "#ffb239" },
  { id: "graphite", name: "Graphite", bg: "#151517", accent: "#ffb239" },
  { id: "midnight", name: "Midnight", bg: "#070b1a", accent: "#7aa2ff" },
  { id: "forest", name: "Forest", bg: "#07130d", accent: "#5fe3a1" },
  { id: "crimson", name: "Crimson", bg: "#140609", accent: "#ff5c74" },
  { id: "violet", name: "Violet", bg: "#0e0819", accent: "#b794ff" },
  { id: "sand", name: "Sand", bg: "#f4eee2", accent: "#e0692e" },
];

export const ACCENTS = ["#ffb239", "#ff7a45", "#ff5c74", "#ff7ad9", "#b794ff", "#7aa2ff", "#4fd8eb", "#5fe3a1", "#c8f04a", "#ffffff"];

type Rgb = [number, number, number];
const parse = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const hexOf = (c: Rgb) => "#" + c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
const mix = (a: Rgb, b: Rgb, t: number) => a.map((v, i) => v + (b[i] - v) * t) as Rgb;
function light(c: Rgb): number {
  const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
export function contrast(a: string, b: string): number {
  const [x, y] = [light(parse(a)), light(parse(b))].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/** The few colours that can't be mixed in CSS: what is readable on the background and accent. */
export function palette(bg: string, accent: string) {
  const ink = contrast(bg, "#ffffff") >= contrast(bg, "#0a0a0a") ? "#ffffff" : "#0a0a0a";
  // Text sits on surfaces a little lighter or darker than the background, so aim above 4.5.
  let text = accent;
  for (let t = 0.1; t <= 1 && contrast(text, bg) < 5.5; t += 0.1) text = hexOf(mix(parse(accent), parse(ink), t));
  return { bg, accent, ink, text, onAccent: contrast(accent, "#0a0a0a") >= contrast(accent, "#ffffff") ? "#0a0a0a" : "#ffffff" };
}

export function applyTheme(look: { bg: string; accent: string }) {
  const p = palette(look.bg, look.accent);
  const root = document.documentElement;
  root.style.setProperty("--bg", p.bg);
  root.style.setProperty("--ink", p.ink);
  root.style.setProperty("--accent", p.accent);
  root.style.setProperty("--accent-text", p.text);
  root.style.setProperty("--accent-ink", p.onAccent);
  root.classList.toggle("light", p.ink !== "#ffffff");
}
