import { test } from "node:test";
import assert from "node:assert/strict";
import { THEMES, ACCENTS, contrast, palette } from "./src/lib/theme.ts";

test("text stays readable for every theme, accent and any custom background", () => {
  const backgrounds = [...THEMES.map((t) => t.bg), "#808080", "#777777", "#ff0000", "#00ff00", "#123456", "#ffff00"];
  for (const bg of backgrounds) {
    for (const accent of [...ACCENTS, ...THEMES.map((t) => t.accent), "#000000", bg]) {
      const p = palette(bg, accent);
      assert.ok(contrast(p.ink, bg) >= 4.4, `ink on ${bg}`);
      assert.ok(contrast(p.text, bg) >= 4.4, `accent ${accent} on ${bg}: ${p.text}`);
      assert.ok(contrast(p.onAccent, accent) >= 4.4, `text on accent ${accent}`);
    }
  }
});

test("the black theme is fully black", () => assert.equal(THEMES[0].bg, "#000000"));
