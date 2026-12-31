// "Import drawing" with a picture in headless Chrome against `zap edit --web` on a small project:
//   1. a PNG chosen in the browser's file dialog is previewed as it is traced, and the outline of its ink lies on the
//      silkscreen after the import;
//   2. the threshold by the keys of its slider, centre lines and a halftone, for a look and in the statement;
//   3. the dialog in Chinese, for a look.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node import-picture.mjs --ui DIR [--zap BIN] [--out DIR]
// Checks the files on disk; writes w98-*.png. Exit code 0 when every check passed.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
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
const pictures = join(repo, "crates/io/zap-io/tests/fixtures/drawings");
mkdirSync(join(repo, "tmp"), { recursive: true });
const project = mkdtempSync(join(repo, "tmp/import-picture-"));
mkdirSync(join(project, "src"));
mkdirSync(out, { recursive: true });
writeFileSync(join(project, "zap.toml"), '[package]\nname = "badge"\n');
writeFileSync(
  join(project, "src/main.zap"),
  `use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  net vin
  net gnd
  let r1 = Resistor(value: 10kΩ ± 1%) { a: vin, b: gnd }
}
`,
);
writeFileSync(
  join(project, "src/main.pcb.zap"),
  "board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))\nplace(r1, at: (35mm, 4mm))\n",
);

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
const source = () => readFileSync(join(project, "src/main.pcb.zap"), "utf8");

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
  const settle = (ms = 1500) => page.waitForTimeout(ms);
  const shot = (name) => page.screenshot({ path: join(out, `w98-${name}.png`) });
  const tab = async (n) => {
    for (let i = 0; i < n; i++) await page.keyboard.press("Tab");
    await settle(300);
  };
  const open = async (command) => {
    await page.keyboard.press("Control+Shift+P");
    await settle();
    await page.keyboard.type(command);
    await settle();
    await page.keyboard.press("Enter");
    await settle(3000);
  };
  const take = async (name) => {
    const chooser = page.waitForEvent("filechooser", { timeout: 15000 });
    await tab(1);
    await page.keyboard.press("Enter");
    await (await chooser).setFiles(join(pictures, name));
    await settle(3000);
  };
  // The way of tracing stands after the button and the width: the menu opens on the first.
  const choose = async (n) => {
    await tab(2);
    await page.keyboard.press("Enter");
    await settle(500);
    for (let i = 0; i < n; i++) await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await settle(3000);
  };
  await page.goto(`${link.split("?")[0]}?user=browser&view=board`, { waitUntil: "load" });
  await settle(10000);

  await open("Import Drawing");
  await take("logo.png");
  await shot("outline");
  // Width, way of tracing, threshold: ten steps down.
  await tab(3);
  for (let i = 0; i < 10; i++) await page.keyboard.press("ArrowLeft");
  await settle(2500);
  await shot("threshold");
  await page.keyboard.press("Control+Enter");
  const want = 'marking(on: silk(top), shape: import_raster("/assets/logo.png", width: 10mm, threshold: 40%).painted())';
  await waitFor("the logo is in the source", () => source().includes(want));
  const copy = join(project, "assets/logo.png");
  check("the file is copied as it is", existsSync(copy) && readFileSync(copy).equals(readFileSync(join(pictures, "logo.png"))));
  await settle(6000);
  await shot("board");

  await open("Import Drawing");
  await take("strokes.png");
  await choose(1);
  await shot("centerline");
  await page.keyboard.press("Escape");
  await settle();
  await open("Import Drawing");
  await take("photo.png");
  await choose(2);
  await shot("halftone");
  await page.keyboard.press("Control+Enter");
  await waitFor("the halftone is in the source", () => source().includes("trace: halftone(pitch: 0.5mm, smallest: 0.16mm)"));

  await page.goto(`${link.split("?")[0]}?user=browser&view=board&lang=zh`, { waitUntil: "load" });
  await settle(10000);
  await open("DXF");
  await take("logo.jpg");
  await shot("zh");
  console.log(source());
} finally {
  await browser.close();
  server.kill("SIGINT");
}
process.exit(failed ? 1 : 0);
