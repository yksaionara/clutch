import { test } from "node:test";
import assert from "node:assert/strict";
import { LENGTHS, clampLength, fromParts, isPreset, lengthName, toParts } from "./src/lib/length.ts";

test("the offered lengths match Medal", () => {
  assert.deepEqual(LENGTHS.map(lengthName), ["15 seconds", "30 seconds", "1 minute", "2 minutes", "3 minutes", "5 minutes"]);
  assert.ok(isPreset(60, 3600));
  assert.ok(!isPreset(75, 3600));
  assert.ok(!isPreset(300, 120), "not offered where the limit is lower");
});

test("minutes and seconds round-trip exactly", () => {
  for (let s = 5; s <= 3600; s++) {
    const p = toParts(s);
    assert.equal(fromParts(p.m, p.s, s, 3600), s);
  }
  assert.deepEqual(toParts(60), { m: "1", s: "00" });
  assert.deepEqual(toParts(65), { m: "1", s: "05" });
});

test("odd input is tidied instead of saved wrong", () => {
  assert.equal(fromParts("0", "90", 30, 3600), 90, "90 seconds is 1:30");
  assert.equal(fromParts("", "45", 30, 3600), 45, "an empty box is zero");
  assert.equal(fromParts("", "", 30, 3600), 30, "nothing typed keeps the old length");
  assert.equal(fromParts("abc", "", 30, 3600), 30);
  assert.equal(fromParts("0", "02", 30, 3600), 5);
  assert.equal(fromParts("99", "00", 30, 3600), 3600);
  assert.equal(clampLength(500, 120), 120);
});
