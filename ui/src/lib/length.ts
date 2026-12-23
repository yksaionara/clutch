// Clip lengths: the ones offered in every length menu, and the minutes : seconds entry for
// any other length.
export const LENGTHS = [15, 30, 60, 120, 180, 300];
export const MIN_LENGTH = 5;
export const MAX_LENGTH = 3600;

export function lengthName(s: number): string {
  if (s < 60) return `${s} seconds`;
  return s === 60 ? "1 minute" : `${s / 60} minutes`;
}

export function isPreset(s: number, max: number): boolean {
  return s <= max && LENGTHS.includes(s);
}

export function clampLength(s: number, max: number): number {
  return Math.min(max, Math.max(MIN_LENGTH, Math.round(s)));
}

export function toParts(s: number): { m: string; s: string } {
  return { m: String(Math.floor(s / 60)), s: String(s % 60).padStart(2, "0") };
}

/** Length for what was typed. `previous` is kept when neither box holds a number. */
export function fromParts(m: string, s: string, previous: number, max: number): number {
  const [min, sec] = [m, s].map((t) => t.replace(/\D/g, ""));
  if (!min && !sec) return previous;
  return clampLength(Number(min) * 60 + Number(sec), max);
}
