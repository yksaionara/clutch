import { test } from "node:test";
import assert from "node:assert/strict";
import { parseNotes } from "./src/lib/notes.ts";

test("release notes show the newest version only, without Markdown marks", () => {
  const md = "# Clutch 0.3.0\r\n\r\n**Clips**\r\n- New `Custom` length\r\n- **Fixed** bars\r\nThanks!\r\n\r\n# Clutch 0.2.0\r\n- old";
  assert.deepEqual(parseNotes(md), [
    { kind: "head", text: "Clips" },
    { kind: "item", text: "New Custom length" },
    { kind: "item", text: "Fixed bars" },
    { kind: "text", text: "Thanks!" },
  ]);
  assert.deepEqual(parseNotes(""), []);
});
