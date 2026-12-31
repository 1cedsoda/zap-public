// "Import drawing" in headless Chrome against `zap edit --web` on a small project:
//   1. a DXF file of the project becomes the outline of the board, one layer of it picked in the dialog;
//   2. an SVG logo chosen in the browser's file dialog is copied into `assets/` and lies on the silkscreen;
//   3. an SVG dropped on the window opens the dialog with it;
//   4. the dialog in Chinese, for a look.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node import-drawing.mjs --ui DIR [--zap BIN] [--out DIR]
// Checks the files on disk; writes w97-*.png. Exit code 0 when every check passed.
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};
const zap = resolve(opt("zap", join(repo, "target/debug/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const out = resolve(opt("out", join(repo, "crates/ui/zap-ui/evidence")));
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");
const drawings = join(repo, "crates/io/zap-io/tests/fixtures/drawings");
const work = join(repo, "tmp/import-drawing");
const project = join(work, "badge");

rmSync(work, { recursive: true, force: true });
mkdirSync(join(project, "src"), { recursive: true });
mkdirSync(join(project, "mech"));
mkdirSync(out, { recursive: true });
writeFileSync(join(project, "zap.toml"), '[package]\nname = "badge"\n');
writeFileSync(
  join(project, "src/main.zap"),
  `use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  net vin
  net mid
  net gnd
  let r1 = Resistor(value: 10kΩ ± 1%) { a: vin, b: mid }
  let r2 = Resistor(value: 10kΩ ± 1%) { a: mid, b: gnd }
}
`,
);
writeFileSync(
  join(project, "src/main.pcb.zap"),
  "place(r1, at: (15mm, 12mm))\nplace(r2, at: (45mm, 12mm))\n",
);
cpSync(join(drawings, "enclosure.dxf"), join(project, "mech/enclosure.dxf"));

let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${detail}`}`);
  if (!ok) failed = true;
}
async function waitFor(what, test, ms = 60000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const value = await test();
    if (value) return value;
    await new Promise((r) => setTimeout(r, 200));
  }
  check(what, false, "timed out");
  return null;
}
const sources = () =>
  ["src/main.zap", "src/main.pcb.zap"].map((f) => readFileSync(join(project, f), "utf8")).join("\n");

const server = spawn(zap, ["edit", project, "--web", "--no-open", "--listen", "127.0.0.1:0", "--ui", ui]);
let said = "";
for (const stream of [server.stdout, server.stderr]) stream.on("data", (d) => (said += d));
const browser = await chromium.launch({
  executablePath: "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
try {
  const link = await waitFor("a link", () => said.match(/https?:\/\/\S+\?t=\S+/)?.[0]);
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const login = await context.newPage();
  await login.goto(link, { waitUntil: "load" });
  await login.close();
  const page = await context.newPage();
  page.on("pageerror", (e) => check("no page error", false, e.message));
  page.on("console", (m) => m.type() === "error" && console.log(`     console: ${m.text()}`));
  const settle = (ms = 1500) => page.waitForTimeout(ms);
  const shot = (name) => page.screenshot({ path: join(out, `w97-${name}.png`) });
  await page.goto(`${link.split("?")[0]}?user=browser&view=board`, { waitUntil: "load" });
  await settle(10000);
  const open = async (command = "Import Drawing") => {
    await page.keyboard.press("Control+Shift+P");
    await settle();
    await page.keyboard.type(command);
    await settle();
    await page.keyboard.press("Enter");
    await settle(3000);
  };

  await open();
  await shot("dialog-dxf");
  // The file is focused: the part comes after the button beside it.
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await settle(500);
  await page.keyboard.press("Enter");
  await settle();
  await shot("dialog-layers");
  // Everything shown, 0, Defpoints, BOARD: the menu opens on the first.
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await settle(2500);
  await shot("dialog-outline");
  await page.keyboard.press("Control+Enter");
  await waitFor("the outline is in the source", () => sources().includes('board_outline(import_shape("/mech/enclosure.dxf", layer: "BOARD").closed())'));
  await settle(5000);
  await page.keyboard.press("Alt+0");
  await settle(3000);
  await shot("board-outline");

  await open();
  const chooser = page.waitForEvent("filechooser", { timeout: 15000 });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await (await chooser).setFiles(join(drawings, "logo.svg"));
  await settle(3000);
  await shot("dialog-svg");
  // Part, size, then the box that "fit" asks for.
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await settle();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await settle();
  await page.keyboard.press("Tab");
  await page.keyboard.type("24mm 12mm");
  // Import as, side, draw, position.
  for (let i = 0; i < 4; i++) await page.keyboard.press("Tab");
  await page.keyboard.type("30mm 26mm");
  await settle(2500);
  await shot("dialog-logo");
  await page.keyboard.press("Control+Enter");
  await waitFor("the logo is in the source", () => /marking\(on: silk\(top\), shape: import_shape\("\/assets\/logo.svg", fit: \(24mm, 12mm\)\).painted\(\).translate\(by: \(30mm, 26mm\)\)\)/.test(sources()));
  check("the file is copied as it is", existsSync(join(project, "assets/logo.svg")) && readFileSync(join(project, "assets/logo.svg")).equals(readFileSync(join(drawings, "logo.svg"))));
  await settle(6000);
  await shot("board-logo");

  await page.evaluate((text) => {
    const data = new DataTransfer();
    data.items.add(new File([text], "dropped.svg", { type: "image/svg+xml" }));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
  }, readFileSync(join(drawings, "logo.svg"), "utf8"));
  await settle(3000);
  await shot("dropped");
  await page.keyboard.press("Escape");
  await page.goto(`${link.split("?")[0]}?user=browser&view=board&lang=zh`, { waitUntil: "load" });
  await settle(10000);
  await open("DXF");
  await shot("dialog-zh");
  console.log(sources());
} finally {
  await browser.close();
  server.kill("SIGINT");
}
process.exit(failed ? 1 : 0);
