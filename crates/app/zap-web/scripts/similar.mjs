// Find similar parts and edit them together, in headless Chrome: `zap edit --web` on a small project.
//   1. Shift-F on a capacitor finds those of the same kind, value and footprint; the keyboard alone ticks another
//      likeness and writes a new value;
//   2. the values are written where each is stated, as one step that one undo takes back; the `default` stays and
//      the editor says so;
//   3. "Select them" selects them, and Shift-E edits what is selected;
//   4. the dialog in Chinese.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node similar.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes similar-*.png. Exit code 0 when every check passed.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : fallback);
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const out = resolve(opt("out", join(repo, "tmp/similar")));
const project = join(repo, "tmp/similar-work");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const files = {
  "zap.toml": '[package]\nname = "similar"\n',
  "src/main.zap": `use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::*

module Filter(c: Capacitance) {
  port a: Net
  port b: Net
  let small = Capacitor(value: c, package: ChipCap(I0402)) { a: a, b: b }
  let large = Capacitor(value: 100nF ± 10%, package: ChipCap(I0603)) { a: a, b: b }
}
module Main() {
  port vin: Net
  port gnd: Net
  let c1 = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c2 = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c3 = Capacitor(value: 1µF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c4 = Capacitor(package: ChipCap(I0402)) { a: vin, b: gnd }
  let f = Filter(c: 100nF ± 10%) { a: vin, b: gnd }
  let r = Resistor(value: 1kΩ, package: Chip(I0402)) { a: vin, b: gnd }
  default Capacitor(value: 100nF ± 10%)
}
`,
};
mkdirSync(out, { recursive: true });
rmSync(project, { recursive: true, force: true });
mkdirSync(join(project, "src"), { recursive: true });
for (const [path, text] of Object.entries(files)) writeFileSync(join(project, path), text);

let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
  if (!ok) failed = true;
}
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function until(what, test, ms = 30000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
    const value = await test();
    if (value) return value;
  }
  throw new Error(`timed out waiting for ${what}`);
}
const port = await new Promise((ok) => {
  const s = createServer().listen(0, "127.0.0.1", () => {
    const { port } = s.address();
    s.close(() => ok(port));
  });
});
const api = `http://127.0.0.1:${port}`;
const headers = { authorization: "Bearer similar", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "similar", "--listen", `127.0.0.1:${port}`],
  { stdio: "ignore" },
);
process.on("exit", () => server.kill("SIGINT"));
await until("zap edit", () => fetch(`${api}/api/project`, { headers }).then((r) => r.ok, () => false));

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
const [link] = await (await fetch(`${api}/api/login-links`, { method: "POST", headers })).json();
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const page = await context.newPage();
page.on("pageerror", (e) => check("no page error", false, e.message));
let frame;
page.on("console", (m) => {
  const at = m.text().indexOf("[zap-probe] ");
  const said = at < 0 ? {} : JSON.parse(m.text().slice(at + 12));
  if (said.frame) frame = said.frame;
});
async function open(query) {
  frame = undefined;
  await page.goto(`${api}/?user=hand&probe=1&${query}`, { waitUntil: "load" });
  await until("a frame", () => frame);
  await sleep(2500);
}
const shot = (name) => page.screenshot({ path: join(out, `similar-${name}.png`) });
const text = (path) => (existsSync(join(project, path)) ? readFileSync(join(project, path), "utf8") : "");
const written = (path, before) =>
  until(`a change of ${path}`, () => text(path) !== before && { now: text(path) }).then(({ now }) => now);

const main = "src/main.zap";
const count = (all, part) => all.split(part).length - 1;
async function press(key, times = 1) {
  for (let i = 0; i < times; i++) await page.keyboard.press(key);
  await sleep(700);
}
async function value(typed) {
  await press("Control+a");
  await page.keyboard.type(typed);
  await sleep(300);
}

try {
  const start = text(main);
  await open("view=schematic&lang=en&select=c1");
  await press("Shift+F");
  await sleep(800);
  await shot("found-en");
  // From the value back over the parameter, "same block" and "purpose" to "footprint".
  await press("Shift+Tab", 4);
  await press("Space");
  await shot("any-footprint");
  await press("Space");
  await press("Tab", 4);
  await value("220nF ± 10%");
  await shot("typed");
  await press("Control+Enter");
  const all = await written(main, start);
  await sleep(2500);
  await shot("changed");
  check("each value is written where it is stated", count(all, "220nF") === 3, all);
  check("the block's call has it, not the part inside", all.includes("Filter(c: 220nF ± 10%)") && all.includes("value: c,"));
  check("the default stays", all.includes("default Capacitor(value: 100nF ± 10%)"));
  check("another value and another footprint stay", all.includes("value: 1µF ± 10%") && count(all, "100nF") === 2);
  await press("Control+z");
  check("one undo takes all of it back", (await written(main, all)) === start);
  await sleep(1500);

  await open("view=schematic&lang=en&select=c1");
  await press("Shift+F");
  await sleep(800);
  await press("Tab", 2);
  await press("Enter");
  await shot("selected");
  await press("Shift+E");
  await sleep(800);
  await shot("together-en");
  await value("330nF ± 10%");
  await press("Control+Enter");
  const together = await written(main, start);
  check("what was selected changes together", count(together, "330nF") === 3, together);

  await open("view=schematic&lang=zh&select=c1");
  await press("Shift+F");
  await sleep(800);
  await shot("found-zh");
  await press("Escape");
  check("Escape writes nothing", text(main) === together);
  await open("lang=zh&view=board&select=c1");
  await press("Shift+E");
  await sleep(800);
  await shot("together-zh-board");
} catch (error) {
  check("the run", false, String(error.stack ?? error));
  await shot("failure");
}
await browser.close();
process.exit(failed ? 1 : 0);
