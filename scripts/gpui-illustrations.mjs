// Usage: node scripts/gpui-illustrations.mjs
// Exports src/components/BrandIllustration.tsx to the native app's assets.
// `var(--token)` stays in the files; the app fills it from the active theme.
import { writeFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

const KINDS =
  "drop sweep clean history duplicates search-empty dev-runtimes rules compare no-changes error desktop-only cloud-missing".split(
    " ",
  );

const server = await createServer({
  server: { middlewareMode: true },
  appType: "custom",
  logLevel: "error",
});
const { default: BrandIllustration } = await server.ssrLoadModule(
  "/src/components/BrandIllustration.tsx",
);
for (const kind of KINDS) {
  const svg = renderToStaticMarkup(createElement(BrandIllustration, { kind }))
    .replace(/^<svg/, '<svg xmlns="http://www.w3.org/2000/svg"')
    .replace(/ (class|aria-hidden|focusable)="[^"]*"/g, "");
  writeFileSync(
    new URL(
      `../crates/dustbunny-gpui/assets/illustrations/${kind}.svg`,
      import.meta.url,
    ),
    `${svg}\n`,
  );
}
await server.close();
