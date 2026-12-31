// The workbench in headless Chrome against a running editor server (`zap edit --web`) on a copy of
// examples/sensor-node: docks and splits by mouse and keyboard, and the arrangement after a reload. The checks
// read what the browser stored (`zap.workbench:<server>|<project>` in its local storage).
// Usage: PW_DIR=<dir with node_modules/playwright-core> node workbench.mjs <login link> <out dir>
// Writes workbench-*.png; exit code 0 when every check passed.
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";

const require = createRequire(process.env.PW_DIR + "/");
const { chromium } = require("playwright-core");
const [link, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  executablePath: "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${JSON.stringify(detail)}`}`);
  if (!ok) failed = true;
}

const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
// The link works once: it logs the whole context in.
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const page = await context.newPage();
page.on("pageerror", (e) => check("no page error", false, e.message));
let synced;
page.on("console", (m) => {
  if (m.text().includes('"frame"')) synced?.();
});
const url = `${link.split("?")[0]}?user=browser&probe=1`;
async function load() {
  const drawn = new Promise((ok) => (synced = ok));
  await page.goto(url, { waitUntil: "load" });
  await Promise.race([drawn, page.waitForTimeout(90000)]);
  await page.waitForTimeout(4000);
}
const saved = () =>
  page.evaluate(() => {
    const key = Object.keys(localStorage).find((k) => k.startsWith("zap.workbench:"));
    return key ? JSON.parse(localStorage.getItem(key)) : null;
  });
const settle = () => page.waitForTimeout(1500);
const shot = (name) => page.screenshot({ path: `${out}/workbench-${name}.png` });
async function drag(from, to) {
  await page.mouse.move(...from);
  await page.mouse.down();
  for (let i = 1; i <= 10; i++) {
    await page.mouse.move(from[0] + ((to[0] - from[0]) * i) / 10, from[1] + ((to[1] - from[1]) * i) / 10);
    await page.waitForTimeout(60);
  }
  await page.mouse.up();
  await settle();
}
async function key(keys) {
  await page.keyboard.press(keys);
  await settle();
}
const tabs = (node) => (node.kind === "pane" ? node.tabs : node.children.map(tabs));
// The icon strips at both ends of the status bar.
const strip = { project: [19, 889], outline: [39, 889], search: [59, 889], library: [79, 889] };
Object.assign(strip, { inspector: [1283, 889], findings: [1303, 889], layers: [1323, 889], quote: [1343, 889], ready: [1363, 889], session: [1383, 889] });
async function pick(panel) {
  await page.mouse.click(...strip[panel]);
  await settle();
  return saved();
}

await load();
await shot("start");
await drag([390, 44], [1080, 450]);
let now = await saved();
check("a tab dropped on the right edge splits side by side", JSON.stringify(tabs(now.centre)) === '[["view:schematic"],["view:board"]]' && now.centre.row, now);
await key("Alt+5");
now = await saved();
check("the code opens left of the canvas", JSON.stringify(tabs(now.centre)) === '[["view:schematic"],["file:src/main.zap"],["view:board"]]', now);
await shot("three-panes");

for (const panel of ["outline", "search", "library"]) {
  now = await pick(panel);
  check(`the left dock switches to ${panel}`, now.left.open && now.left.panel === panel, now.left);
  if (panel === "library") await shot("library");
}
for (const panel of ["findings", "quote", "ready", "session", "layers"]) {
  now = await pick(panel);
  check(`the right dock switches to ${panel}`, now.right.open && now.right.panel === panel, now.right);
  if (panel !== "findings") await shot(panel);
}
await page.mouse.click(1381, 247);
await settle();
await shot("layer-hidden");
await page.mouse.click(1381, 247);
now = await pick("layers");
check("a second click on the active icon closes the dock", !now.right.open, now.right);
await key("Control+Alt+b");
now = await saved();
check("ctrl-alt-b opens it again with the same panel", now.right.open && now.right.panel === "layers", now.right);
await pick("outline");
await key("Control+b");
now = await saved();
check("ctrl-b closes the left dock", !now.left.open && now.left.panel === "outline", now.left);
await drag([1119, 300], [1040, 300]);
now = await saved();
check("the separator resizes the right dock", now.right.width > 340 && now.right.width < 380, now.right);
await shot("arranged");

const before = await saved();
await load();
await shot("reloaded");
// Any change saves the whole arrangement: two toggles bring back what the window restored.
await key("Control+Alt+b");
await key("Control+Alt+b");
const after = await saved();
check("the tabs and splits are there after a reload", JSON.stringify(tabs(after.centre)) === JSON.stringify(tabs(before.centre)), after.centre);
check("the docks are as they were", JSON.stringify([after.left, after.right]) === JSON.stringify([before.left, before.right]), after);
await browser.close();
process.exit(failed ? 1 : 0);
