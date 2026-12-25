// One continuous grid. The first clip of each day carries the date above it, and a row only
// gets taller when it contains such a label. Only visible rows and a small overscan are
// kept in the DOM.
export const GAP = 18;
export const LABEL = 44;
/** Title and details under a thumbnail. */
export const BODY = 58;
/** Smallest width of a card. */
export const WIDE = 268;
export const NARROW = 184;

export interface Cell<T> {
  clip: T;
  label: string;
}
export interface GridRow<T> {
  top: number;
  height: number;
  labelled: boolean;
  cells: Cell<T>[];
}

export function layout<T>(groups: { label: string; clips: T[] }[], width: number, compact: boolean) {
  const columns = Math.max(1, Math.floor((width + GAP) / ((compact ? NARROW : WIDE) + GAP)));
  const cardHeight = Math.ceil(((width + GAP) / columns - GAP) * 9 / 16) + BODY;
  const cells: Cell<T>[] = groups.flatMap((g) => g.clips.map((clip, i) => ({ clip, label: i ? "" : g.label })));
  const rows: GridRow<T>[] = [];
  let height = 0;
  for (let i = 0; i < cells.length; i += columns) {
    const slice = cells.slice(i, i + columns);
    const labelled = slice.some((c) => c.label);
    const h = cardHeight + (labelled ? LABEL : 0) + GAP;
    rows.push({ top: height, height: h, labelled, cells: slice });
    height += h;
  }
  return { rows, height, columns, rowHeight: cardHeight + LABEL + GAP };
}

export function visibleRows<T extends { top: number }>(rows: T[], scroll: number, height: number, margin: number) {
  function lowerBound(y: number) {
    let lo = 0, hi = rows.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (rows[mid].top < y) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }
  return rows.slice(Math.max(0, lowerBound(scroll - margin) - 1), lowerBound(scroll + height + margin));
}
