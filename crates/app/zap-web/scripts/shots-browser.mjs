// The evidence of zap-web in headless Chrome (WebGL2 on SwiftShader) against a running editor server
// (`zap edit --web`): the board in 2D and 3D, the schematic, the inspector, and a text edit that goes to
// the server, comes back as findings, and is on disk.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node shots-browser.mjs <login link> <out dir>
// Writes web-*.png and web.console.log (console output, WebGL renderer, errors).
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";

const require = createRequire(process.env.PW_DIR + "/");
const { chromium } = require("playwright-core");
const [link, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  executablePath: "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
// The link works once: it logs the whole context in.
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const base = link.split("?")[0];
const log = [];
const settle = Number(process.env.SETTLE ?? 12000);
async function open(name, query) {
  const tab = await context.newPage();
  tab.on("console", (m) => log.push(`[${name}] [${m.type()}] ${m.text()}`));
  tab.on("pageerror", (e) => log.push(`[${name}] [pageerror] ${e.message}`));
  await tab.goto(`${base}?user=browser&${query}`, { waitUntil: "load" });
  await tab.waitForTimeout(settle);
  return tab;
}
async function shot(name, query) {
  const tab = await open(name, query);
  await tab.screenshot({ path: `${out}/web-${name}.png` });
  console.log(`web-${name}`);
  return tab;
}

let tab = await shot("board", "view=board");
log.push(`renderer: ${await tab.evaluate(() => {
  const gl = document.createElement("canvas").getContext("webgl2");
  const info = gl && gl.getExtension("WEBGL_debug_renderer_info");
  return info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : String(gl);
})}`);
await tab.close();
await (await shot("board-3d", "view=3d")).close();
await (await shot("schematic", "view=schematic")).close();
await (await shot("inspector", "view=board&select=mcu")).close();


// A text edit: typed into the code view, sent as edit_text; the server's findings come back.
tab = await shot("text-before", "open=src/main.zap:114&panel=findings");
await tab.keyboard.press("End");
await tab.keyboard.press("Enter");
await tab.keyboard.type("let oops = NoSuchPart()", { delay: 30 });
await tab.waitForTimeout(6000);
await tab.screenshot({ path: `${out}/web-text-after.png` });
console.log("web-text-after");

await tab.close();

writeFileSync(`${out}/web.console.log`, log.join("\n") + "\n");
await browser.close();
