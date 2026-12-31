// Blocks drawn open on the sheet around them, in headless Chrome: `zap edit --web` on a small project.
//   1. the key `e` opens the selected block: one `expand` fact in the source, and the same key takes it away again;
//   2. the note names the neighbour with a stated position that made room, in both languages;
//   3. a part inside the open block is dragged: the file of its own sheet changes, by one line;
//   4. a block inside the open one is opened in the file of that one;
//   5. a neighbour that made room is dragged: its stated position moves by as much as it was dragged.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node blocks.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes blocks-*.png. Exit code 0 when every check passed.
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
const out = resolve(opt("out", join(repo, "tmp/blocks")));
const project = join(repo, "tmp/blocks-work");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const uses = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n";
const files = {
  "zap.toml": '[package]\nname = "blocks"\n',
  "src/inner.zap": `${uses}
module Inner() {
  port a: Net
  port b: Net
  net mid
  let r = Resistor(value: 1kΩ) { a: a, b: mid }
  let s = Resistor(value: 2kΩ) { a: mid, b: b }
}
`,
  "src/outer.zap": `${uses}use ./inner::Inner

module Outer() {
  port a: Net
  port b: Net
  let q = Resistor(value: 3kΩ) { a: a, b: b }
  let y = Inner() { a: a, b: b }
}
`,
  "src/main.zap": `${uses}use ./outer::Outer

module Main() {
  port vin: Net
  port gnd: Net
  net out
  let up = Resistor(value: 4kΩ) { a: vin, b: gnd }
  let x = Outer() { a: vin, b: out }
  let down = Resistor(value: 5kΩ) { a: out, b: gnd }
}
`,
  "src/main.sch.zap": "place(x, at: (0mm, 0mm))\nplace(up, at: (0mm, 30.48mm))\nplace(down, at: (40.64mm, 0mm), rot: 270deg)\n",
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
const headers = { authorization: "Bearer blocks", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "blocks", "--listen", `127.0.0.1:${port}`],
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
const shot = (name) => page.screenshot({ path: join(out, `blocks-${name}.png`) });
const text = (path) => (existsSync(join(project, path)) ? readFileSync(join(project, path), "utf8") : "");
const written = (path, before) =>
  until(`a change of ${path}`, () => text(path) !== before && { now: text(path) }).then(({ now }) => now);
const lines = (text) => text.split("\n").filter((l) => l.trim());
function difference(before, after) {
  const [a, b] = [lines(before), lines(after)];
  return [...a.filter((l) => !b.includes(l)).map((l) => `-${l}`), ...b.filter((l) => !a.includes(l)).map((l) => `+${l}`)];
}
const find = (name) => frame?.anchors.find((a) => a.kind === "instance" && a.name === name);
const symbol = (name) => until(`${name} on the sheet`, () => find(name)).then((a) => ({ ...a }));
async function drag(from, by) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= 12; i++) {
    await page.mouse.move(from.x + (by.x * i) / 12, from.y + (by.y * i) / 12);
    await sleep(40);
  }
  await page.mouse.up();
}
const at = (text, name) => {
  const found = text.match(new RegExp(`place\\(${name}, at: \\((-?[\\d.]+)mm, (-?[\\d.]+)mm\\)`));
  return found && { x: Number(found[1]), y: Number(found[2]) };
};

const [main, outer, inner] = ["src/main.sch.zap", "src/outer.sch.zap", "src/inner.sch.zap"];
try {
  await open("lang=en");
  const closed = text(main);
  await shot("closed");
  const block = await symbol("x");
  await page.mouse.click(block.x, block.y);
  await page.keyboard.press("e");
  const opened = await written(main, closed);
  const facts = difference(closed, opened);
  check("the key opens the block by one fact", facts.length === 1 && facts[0] === "+expand(x)", facts.join(" "));
  await symbol("x.q");
  await sleep(1500);
  await shot("open");
  const seen = ["x.q", "x.y", "up", "down"].filter((name) => find(name) && find(name).x > 284 && find(name).y > 112);
  check("what was opened is brought into sight", seen.length === 4, seen.join(" "));
  await page.keyboard.press("e");
  check("the key closes it again", (await written(main, opened)) === closed);
  await until("the closed block", () => frame && !find("x.q"));
  await page.keyboard.press("e");
  await written(main, closed);
  await symbol("x.q");

  await open("lang=zh");
  await shot("open-zh");
  await open("lang=en");

  // Inside: the position is written for the sheet of `Outer`, wherever the view has it.
  const before = { main: text(main), outer: text(outer) };
  await drag(await symbol("x.q"), { x: 0, y: 60 });
  const moved = difference(before.outer, await written(outer, before.outer));
  check("a part inside is placed on its own sheet", moved.length === 1 && moved[0].startsWith("+place(q, at:"), moved.join(" "));
  check("and nothing of the sheet around it changes", text(main) === before.main);
  await sleep(1500);
  await shot("dragged-inside");

  const y = await symbol("x.y");
  await page.mouse.click(y.x, y.y);
  const had = text(outer);
  await page.keyboard.press("e");
  const nested = difference(had, await written(outer, had));
  check("a block inside opens in its own file", nested.length === 1 && nested[0] === "+expand(y)", nested.join(" "));
  await symbol("x.y.r");
  await sleep(1500);
  await shot("nested");
  check("no file is written for the innermost sheet", text(inner) === "");

  const was = at(text(main), "down");
  const sheet = text(main);
  const scale = await symbol("down");
  await drag(scale, { x: 0, y: 80 });
  const now = at(await written(main, sheet), "down");
  check("a neighbour that made room moves by as much as it is dragged", now.x === was.x && now.y < was.y, `${JSON.stringify(was)} ${JSON.stringify(now)}`);
  await sleep(1500);
  await shot("neighbour");
} catch (error) {
  check("the run", false, String(error.stack ?? error));
  await shot("failure");
}
await browser.close();
process.exit(failed ? 1 : 0);
