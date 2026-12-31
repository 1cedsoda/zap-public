// The parts view, in headless Chrome: `zap edit --web` on a small project, with KiCad's library on this machine
// (`zap library fetch`; its place by ZAP_PACKAGES).
//   1. ten parts of the boards in examples/boards are found and placed without leaving the editor, one of them from
//      KiCad's library, which the project did not have before;
//   2. an agent finds the same parts, reads their pages and proposes them by the API;
//   3. the view in English and Chinese, with filters.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node parts.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes parts-*.png. Exit code 0 when every check passed.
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
const out = resolve(opt("out", join(repo, "tmp/parts")));
const project = join(repo, "tmp/parts-work");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const files = {
  "zap.toml": '[package]\nname = "parts"\n',
  "src/main.zap": `use std::electrical::Net

module Main() {
  port vin: Net
  port gnd: Net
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
const headers = { authorization: "Bearer parts", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "parts", "--listen", `127.0.0.1:${port}`],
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
const shot = (name) => page.screenshot({ path: join(out, `parts-${name}.png`) });
// The most rows of the part's page, one after the other, that show nothing.
const emptiest = (png) =>
  page.evaluate(async (data) => {
    const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const g = new OffscreenCanvas(image.width, image.height).getContext("2d");
    g.drawImage(image, 0, 0);
    const [x, y, w, h] = [8, 522, 220, 350];
    const { data: px } = g.getImageData(x, y, w, h);
    const ground = g.getImageData(3, y, 1, 1).data;
    let [run, most] = [0, 0];
    for (let row = 0; row < h; row++) {
      const at = row * w * 4;
      let empty = true;
      for (let i = at; i < at + w * 4 && empty; i++) empty = Math.abs(px[i] - ground[i % 4]) < 12;
      run = empty ? run + 1 : 0;
      most = Math.max(most, run);
    }
    return most;
  }, png.toString("base64"));
const text = (path) => (existsSync(join(project, path)) ? readFileSync(join(project, path), "utf8") : "");
const written = (path, before) =>
  until(`a change of ${path}`, () => text(path) !== before && { now: text(path) }).then(({ now }) => now);

const main = "src/main.zap";
// What is typed, the component it has to place, and the source. All are on boards of examples/boards.
const PARTS = [
  ["ap2112k33", "Ap2112k33", "std"],
  ["usblc62sc6", "Usblc62sc6", "std"],
  ["usb4105", "Usb4105", "std"],
  ["c191kgkt", "LtstC191kgkt", "std"],
  ["rp2040", "Rp2040", "std"],
  ["w25q16", "W25q16jv", "std"],
  ["abm8", "Abm8Crystal12mhz", "std"],
  ["Resistor(value: 10kΩ ± 1%, package: Chip(I0603))", "Resistor", "family"],
  ["Capacitor(value: 100nF ± 10%, package: ChipCap(I0402))", "Capacitor", "family"],
  ["CH340C", "", "kicad"],
];
const count = (all, part) => all.split(part).length - 1;
async function press(key, times = 1) {
  for (let i = 0; i < times; i++) await page.keyboard.press(key);
  await sleep(300);
}
async function search(words) {
  await page.mouse.click(120, 78);
  await press("Control+a");
  await page.keyboard.insertText(words);
  await sleep(1500);
}

try {
  await open("view=schematic&lang=en&panel=library");
  await shot("empty-en");
  for (const [i, [words, name, source]] of PARTS.entries()) {
    const before = text(main);
    await search(words);
    // Source, package, price, stock, then the list.
    await press("Tab", 5);
    await press("ArrowDown");
    await sleep(source === "kicad" ? 6000 : 3500);
    await shot(`page-${i}`);
    // From the list to "Use".
    await press("Tab");
    await press("Enter");
    await sleep(source === "kicad" ? 6000 : 1000);
    await page.mouse.click(420 + (i % 5) * 130, 300 + Math.floor(i / 5) * 280);
    const now = await written(main, before).catch(() => before);
    const placed = now.split("\n").filter((l) => /^ +let /.test(l) && !before.includes(l)).join(" ");
    check(`${words} is placed`, source === "kicad" ? /= ch340c\(/i.test(placed) : placed.includes(`= ${name}(`), placed);
    await sleep(1500);
  }
  await shot("ten");
  const all = text(main);
  check("ten parts are in the text", count(all, "\n  let ") === 10, all);
  check("the library is a dependency", text("zap.toml").includes("kicad"), text("zap.toml"));

  const ask = async (path) => (await fetch(`${api}${path}`, { headers })).json();
  let found = 0;
  for (const [words, , source] of PARTS) {
    const key = words.includes("(") ? "like" : "words";
    const { result } = await ask(`/q/parts?${key}=${encodeURIComponent(words)}&limit=1`);
    const hit = (result.items.hits ?? [])[0];
    if (!hit) continue;
    const like = key === "like" ? `&like=${encodeURIComponent(words)}` : "";
    const id = `source=${encodeURIComponent(hit.source)}&id=${encodeURIComponent(hit.id)}`;
    const answer = await ask(`/q/part?${id}${like}&drawings=true`);
    const it = answer.result?.items;
    const whole = it?.symbol && it?.footprint && it?.pins.length > 0 && it?.statement;
    check(`an agent reads the page of ${hit.id}`, whole, whole ? it.statement.trim().split("\n").at(-1) : JSON.stringify(it?.notes ?? answer));
    if (whole) found++;
  }
  check("an agent finds all ten", found === 10, String(found));
  const args = JSON.stringify({ component: "std::parts::Ap2112k33", name: "u_agent" });
  const proposed = await fetch(`${api}/command/design.insert_part`, { method: "POST", headers: { ...headers, "content-type": "application/json" }, body: args });
  const said = await proposed.text();
  check("an agent's part waits as a proposal", proposed.ok && said.includes("proposal"), said.slice(0, 200));

  await open("view=schematic&lang=zh&panel=library");
  await search("ldo");
  await press("Tab", 5);
  await press("ArrowDown");
  await sleep(3500);
  await shot("page-zh");
  await page.mouse.move(120, 700);
  await page.mouse.wheel(0, 330);
  await sleep(800);
  await shot("page-zh-lower");
  await search("ap2112k33");
  await press("Tab", 5);
  await press("ArrowDown");
  await sleep(3500);
  await page.mouse.move(120, 800);
  await page.mouse.wheel(0, 200);
  await sleep(800);
  const gap = await emptiest(await shot("page-lower"));
  check("the drawings follow each other", gap < 60, `${gap} px of nothing`);
  await page.mouse.wheel(0, 320);
  await sleep(800);
  await shot("page-lowest");
} catch (error) {
  check("the run", false, String(error.stack ?? error));
  await shot("failure");
}
await browser.close();
process.exit(failed ? 1 : 0);
