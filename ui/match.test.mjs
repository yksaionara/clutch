import { test } from "node:test";
import assert from "node:assert/strict";
import { eventText, markers, matchAt, resultText } from "./src/lib/match.ts";

const ev = (t, kind = "kill", more = {}) => ({ t, kind, agent: "Reyna", how: "Vandal", round: 3, match: 0, ...more });

test("kills get their own marker unless they would overlap", () => {
  const list = [ev(1000), ev(1200), ev(1250, "death"), ev(5000), ev(5900)];
  assert.deepEqual(markers(list, 500).map((m) => [m.t, m.kind, m.events.length]), [[1000, "kill", 2], [1250, "death", 1], [5000, "kill", 1], [5900, "kill", 1]]);
  assert.equal(markers(list, 0).length, 5);
  assert.deepEqual(markers([], 500), []);
});

test("event and result wording", () => {
  assert.equal(eventText(ev(0)), "Killed Reyna · Vandal");
  assert.equal(eventText(ev(0, "death")), "Killed by Reyna · Vandal");
  assert.equal(eventText(ev(0, "death", { agent: "", how: "Spike" })), "Died · Spike");
  assert.equal(eventText(ev(0, "assist", { agent: "", how: "" })), "Assist on an enemy");
  assert.equal(resultText({ result: "won", score: [13, 6] }), "Won 13–6");
  assert.equal(resultText({ result: null, score: null }), "");
});

test("long recordings show the match being played", () => {
  const m = [{ from: 0 }, { from: 60_000 }];
  assert.deepEqual([0, 59_999, 60_000, 90_000].map((t) => matchAt(m, t)), [0, 0, 1, 1]);
});
