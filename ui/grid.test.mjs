import { test } from "node:test";
import assert from "node:assert/strict";
import { GAP, LABEL, WIDE, layout, visibleRows } from "./src/lib/grid.ts";

const clipsOf = (rows) => rows.flatMap((r) => r.cells.map((c) => c.clip));

test("5,000 clips keep a bounded render window, including the final partial row", () => {
  const clips = Array.from({ length: 5000 }, (_, i) => i);
  const grid = layout([{ label: "Today", clips }], 940, false);
  assert.equal(grid.columns, 3);
  assert.deepEqual(clipsOf(grid.rows), clips);
  let peak = 0;
  for (let y = 0; y < grid.height; y += 97) {
    const rows = visibleRows(grid.rows, y, 620, grid.rowHeight);
    assert.ok(rows[0].top <= y);
    assert.ok(rows.at(-1).top + rows.at(-1).height >= Math.min(grid.height, y + 620));
    peak = Math.max(peak, clipsOf(rows).length);
  }
  assert.ok(peak <= 21, `peak ${peak}`);
  assert.equal(clipsOf(visibleRows(grid.rows, grid.height - 620, 620, grid.rowHeight)).at(-1), 4999);
});

test("days flow on in one grid and are labelled on their first clip only", () => {
  assert.deepEqual(visibleRows([], 0, 620, 200), []);
  const groups = [{ label: "Today", clips: [1, 2, 3] }, { label: "Yesterday", clips: [4, 5] }];
  for (const width of [0, 500, 940, 1400]) {
    for (const compact of [true, false]) {
      const grid = layout(groups, width, compact);
      assert.ok(grid.columns >= 1);
      assert.deepEqual(clipsOf(grid.rows), [1, 2, 3, 4, 5]);
      assert.deepEqual(grid.rows.flatMap((r) => r.cells).filter((c) => c.label), [{ clip: 1, label: "Today" }, { clip: 4, label: "Yesterday" }]);
      // Rows are stacked without overlap; only labelled rows have room for a label.
      grid.rows.forEach((r, i) => assert.equal(r.top, i ? grid.rows[i - 1].top + grid.rows[i - 1].height : 0));
      for (const r of grid.rows) assert.equal(r.height, grid.rowHeight - (r.labelled ? 0 : LABEL));
    }
  }
  // Wide enough for all five: both days share a row.
  assert.equal(layout(groups, 5 * WIDE + 4 * GAP, false).rows.length, 1);
});
