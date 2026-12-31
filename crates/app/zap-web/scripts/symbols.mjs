// The style of the standard symbols, in headless Chrome: `zap edit --web` on a small project with two contexts.
//   1. the key `s` asks for the style, a choice writes one `default Symbol(style: iec)` and the sheet follows;
//   2. in a context that states a style of its own the same choice changes that statement;
//   3. the palette offers both styles in English and Chinese;
//   4. no part moves, whatever the style.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node symbols.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes symbols-*.png. Exit code 0 when every check passed.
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
const out = resolve(opt("out", join(repo, "tmp/symbols")));
const project = join(repo, "tmp/symbols-work");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const files = {
  "zap.toml": '[package]\nname = "symbols"\n',
  "src/main.zap": `use std::units::*
use std::electrical::Net
use std::passive::*
use std::symbol::*

component Amp(symbol: Symbol = OpAmp {}) {
  port inn: Net
  port inp: Net
  port out: Net
  port vcc: Net
  port vee: Net
}
component Part(symbol: Symbol) {
  port anode: Net
  port cathode: Net
}
module Main() {
  port vin: Net
  port gnd: Net
  net a
  net b
  net c
  net d
  net e
  let r1 = Resistor(value: 1kΩ) { a: vin, b: a }
  let r2 = Resistor(value: 1kΩ) { a: a, b: gnd }
  let u = Amp() { inn: b, inp: a, out: b, vcc: vin, vee: gnd }
  let d1 = Part(symbol: Diode) { anode: b, cathode: c }
  let d2 = Part(symbol: Zener) { anode: gnd, cathode: c }
  let d3 = Part(symbol: Led) { anode: c, cathode: d }
  let d4 = Part(symbol: Schottky) { anode: d, cathode: e }
  let c1 = Part(symbol: PolarizedCapacitor) { anode: e, cathode: gnd }
}
context Default { root: Main() }
context Europe extends Default {
  default Symbol(style: iec)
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
const headers = { authorization: "Bearer symbols", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "symbols", "--listen", `127.0.0.1:${port}`],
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
  await page.goto(`${api}/?user=hand&probe=1&view=schematic&${query}`, { waitUntil: "load" });
  await until("a frame", () => frame);
  await sleep(2500);
}
const shot = (name) => page.screenshot({ path: join(out, `symbols-${name}.png`) });
const text = (path) => (existsSync(join(project, path)) ? readFileSync(join(project, path), "utf8") : "");
const written = (path, before) =>
  until(`a change of ${path}`, () => text(path) !== before && { now: text(path) }).then(({ now }) => now);

// Parts and pins are anchored on their strokes, which differ between the styles; the wires say where a part connects.
const places = () => JSON.stringify(frame.anchors.filter((a) => a.kind === "net").map((a) => [a.kind, a.name, a.x, a.y]).sort());
const moved = (stood) => {
  const [was, is] = [stood, places()].map((all) => new Set(JSON.parse(all).map((a) => JSON.stringify(a))));
  return [...is].filter((a) => !was.has(a)).join(" ");
};
const stated = (text) => (text.match(/default Symbol\(style: \w+\)/g) ?? []).map((s) => s.slice(22, -1)).join(" ");
const main = "src/main.zap";
async function choose(style) {
  const r = await until("a part", () => frame.anchors.find((a) => a.kind === "instance"));
  await page.mouse.click(r.x, r.y);
  await page.keyboard.press("s");
  await sleep(600);
  await page.keyboard.type(style);
  await sleep(400);
}

try {
  await open("lang=en");
  await shot("ansi");
  const before = text(main);
  const stood = places();
  check("the wires are anchored", JSON.parse(stood).length === 7, stood);
  await choose("IEC");
  await shot("choice-en");
  await page.keyboard.press("Enter");
  const iec = await written(main, before);
  check("the choice writes the default", stated(iec) === "iec iec", stated(iec));
  await sleep(2500);
  await shot("iec");
  check("no part moves", moved(stood) === "", moved(stood));
  await choose("ANSI");
  await page.keyboard.press("Enter");
  const back = stated(await written(main, iec));
  check("the choice changes that statement", back === "ansi iec", back);

  // The choice in the root module is ANSI again; the context states IEC and is over it.
  await page.keyboard.press("Control+Shift+P");
  await sleep(500);
  await page.keyboard.type("Next Context");
  await sleep(500);
  await page.keyboard.press("Enter");
  await sleep(3500);
  await shot("context");
  check("no part moves in the context", moved(stood) === "", moved(stood));
  const own = text(main);
  await choose("ANSI");
  await page.keyboard.press("Enter");
  const over = stated(await written(main, own));
  check("in the context its own statement changes", over === "ansi ansi", over);

  const last = text(main);
  await open("lang=zh");
  await choose("");
  await shot("choice-zh");
  await page.keyboard.press("Escape");
  check("asking writes nothing", text(main) === last);
} catch (error) {
  check("the run", false, String(error.stack ?? error));
  await shot("failure");
}
await browser.close();
process.exit(failed ? 1 : 0);
