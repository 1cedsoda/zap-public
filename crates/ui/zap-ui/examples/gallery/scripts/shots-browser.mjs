// Screenshots of every gallery page in light and dark in headless Chrome (WebGL2 on SwiftShader), plus two
// interactions (a tab dragged into the bottom pane, a select opened with the keyboard).
// Usage: PW_DIR=<dir with node_modules/playwright-core> node shots-browser.mjs <base url> <out dir>
// Serve the `trunk build --release` output (index.html) at <base url>. Writes browser-<page>-<theme>.png and
// browser.console.log (console output, WebGL renderer, errors).
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";

const require = createRequire(process.env.PW_DIR + "/");
const { chromium } = require("playwright-core");
const [base, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const pages = (process.env.PAGES ?? "layout data inputs overlays dialog palette display").split(" ");
const browser = await chromium.launch({
  executablePath: "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const log = [];
const settle = Number(process.env.SETTLE ?? 5000);
async function open(page, theme) {
  const tab = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  tab.on("console", (m) => log.push(`[${page}-${theme}] [${m.type()}] ${m.text()}`));
  tab.on("pageerror", (e) => log.push(`[${page}-${theme}] [pageerror] ${e.message}`));
  await tab.goto(`${base}?page=${page}&theme=${theme}`, { waitUntil: "load" });
  await tab.waitForTimeout(settle);
  return tab;
}
for (const theme of ["light", "dark"]) {
  for (const page of pages) {
    const tab = await open(page, theme);
    await tab.screenshot({ path: `${out}/browser-${page}-${theme}.png` });
    if (page === "layout" && theme === "light") {
      log.push(`renderer: ${await tab.evaluate(() => {
        const gl = document.createElement("canvas").getContext("webgl2");
        const info = gl && gl.getExtension("WEBGL_debug_renderer_info");
        return info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : String(gl);
      })}`);
      // Drag the "Nets" tab onto the bottom pane's tab strip.
      await tab.mouse.move(130, 44);
      await tab.mouse.down();
      await tab.mouse.move(760, 629, { steps: 12 });
      await tab.mouse.up();
      await tab.waitForTimeout(800);
      await tab.screenshot({ path: `${out}/browser-interact-tabdrag-${theme}.png` });
    }
    if (page === "inputs" && theme === "light") {
      await tab.mouse.click(880, 325);
      await tab.keyboard.press("ArrowDown");
      await tab.keyboard.press("ArrowDown");
      await tab.waitForTimeout(800);
      await tab.screenshot({ path: `${out}/browser-interact-select-${theme}.png` });
    }
    await tab.close();
    console.log(`browser-${page}-${theme}`);
  }
}
writeFileSync(`${out}/browser.console.log`, log.join("\n") + "\n");
await browser.close();
