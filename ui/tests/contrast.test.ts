import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

/** WCAG AA for normal text. */
const READABLE = 4.5;

/** Relative luminance of a `#rrggbb` or `oklch(L% C H)` colour. */
function luminance(colour: string): number {
  let rgb: number[];
  if (colour.startsWith("#")) {
    rgb = [1, 3, 5].map((i) => parseInt(colour.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  } else {
    const [lightness, chroma, hue] = [...colour.matchAll(/[\d.]+/g)].map(Number);
    const a = chroma! * Math.cos((hue! * Math.PI) / 180);
    const b = chroma! * Math.sin((hue! * Math.PI) / 180);
    const l = (lightness! / 100 + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const m = (lightness! / 100 - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const s = (lightness! / 100 - 0.0894841775 * a - 1.291485548 * b) ** 3;
    rgb = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  }
  const [r, g, b] = rgb.map((v) => Math.min(1, Math.max(0, v)));
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

test("faint text is readable on the panels of every theme", async () => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const css = readFileSync(new URL("../node_modules/tailwindcss/theme.css", import.meta.url), "utf8");
  const standard = Object.fromEntries([...css.matchAll(/--color-(slate-\d+): ([^;]+);/g)].map((m) => [m[1], m[2]]));
  const vite = await createServer({ root, logLevel: "error", appType: "custom", server: { middlewareMode: true, hmr: false, ws: false, watch: null }, optimizeDeps: { noDiscovery: true } });
  try {
    const { THEMES } = await vite.ssrLoadModule("/src/themes.ts");
    for (const { id, ui } of THEMES as { id: string; ui: Record<string, string> }[]) {
      const level = (name: string) => luminance(ui[name] ?? standard[name]!);
      for (const text of ["slate-300", "slate-400", "slate-500"]) {
        for (const panel of ["slate-950", "slate-900"]) {
          const [low, high] = [level(text), level(panel)].sort((a, b) => a - b);
          const contrast = (high! + 0.05) / (low! + 0.05);
          assert.ok(contrast >= READABLE, `${id}: ${text} on ${panel} has only ${contrast.toFixed(2)}`);
        }
      }
    }
  } finally {
    await vite.close();
  }
});

test("slate-600 is not used for text", async () => {
  const { globSync } = await import("node:fs");
  const src = fileURLToPath(new URL("../src", import.meta.url));
  const found = globSync("**/*.tsx", { cwd: src }).filter((file) => /(^|[\s"'`])text-slate-600\b/m.test(readFileSync(`${src}/${file}`, "utf8")));
  assert.deepEqual(found, []);
});
