import assert from "node:assert/strict";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

test("the palette does not show the description of a host", async () => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const vite = await createServer({ root, logLevel: "error", appType: "custom", server: { middlewareMode: true, hmr: false, ws: false, watch: null }, optimizeDeps: { noDiscovery: true } });
  try {
    const { default: CommandPalette } = await vite.ssrLoadModule("/src/components/CommandPalette.tsx");
    const host = { id: "n-1", group: "SSH", label: "sw-12", hint: "192.0.2.5", description: "private note", run: () => {} };
    const html = renderToStaticMarkup(createElement(CommandPalette, { items: [host], typed: () => [], hostStatus: {}, onClose: () => {} }));
    assert.match(html, /sw-12/);
    assert.match(html, /192\.0\.2\.5/);
    assert.doesNotMatch(html, /private note/);
  } finally {
    await vite.close();
  }
});
