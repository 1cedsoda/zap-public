// The comparison of two states in headless Chrome: `zap edit --web` on a copy of examples/sensor-node that is changed after
// its first commit.
//   1. the overlay of the sheet, and the list one steps through with the arrow keys: the picture goes along;
//   2. the board, and both states side by side with one camera;
//   3. the filters of the bill of materials and the nets; the light theme and Chinese.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node compare.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes compare-*.png. Exit code 0 when every check passed.
import { execFileSync, spawn } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : fallback);
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const out = resolve(opt("out", join(repo, "tmp/compare")));
const project = join(repo, "tmp/compare-work/sensor-node");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

mkdirSync(out, { recursive: true });
rmSync(project, { recursive: true, force: true });
cpSync(join(repo, "examples/sensor-node"), project, { recursive: true });
const git = (...given) =>
  execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", ...given], { cwd: project });
git("init", "-q", "-b", "main");
git("add", "-A");
git("commit", "-q", "-m", "The sensor node");
function edit(path, ...pairs) {
  let text = readFileSync(join(project, path), "utf8");
  for (const [from, to] of pairs) {
    if (!text.includes(from)) throw new Error(`\`${from}\` is not in ${path}`);
    text = text.replace(from, to);
  }
  writeFileSync(join(project, path), text);
}
edit(
  "src/main.zap",
  ["let r_in = Resistor(value: 1kΩ ± 1%", "let r_in = Resistor(value: 2.2kΩ ± 1%"],
  ["  let z_in = Bzx84c3v3() { cathode: mcu.gpio26, anode: gnd }\n", ""],
  ["Bzx84c3v3, ", ""],
  [
    "  // The UART on a 1x4 header",
    "  let r_io = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: io, b: gnd }\n  purpose(r_io, PullDown(io))\n\n  // The UART on a 1x4 header",
  ],
);
edit(
  "src/main.pcb.zap",
  ["place(z_in, at: (47mm, 15mm))\n", "place(r_io, at: (47mm, 12mm))\n"],
  ["place(sensor, at: (51mm, 22mm))", "place(sensor, at: (52mm, 19mm))"],
);
edit(
  "src/main.sch.zap",
  ["near(z_in, r_in.b)\n", ""],
  ["place(sensor, at: (235mm, 150mm))", "place(sensor, at: (260.35mm, 149.86mm))"],
);

let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
  if (!ok) failed = true;
}
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function until(what, test, ms = 60000) {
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
const headers = { authorization: "Bearer compare", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "compare", "--listen", `127.0.0.1:${port}`],
  { stdio: "ignore" },
);
process.on("exit", () => server.kill("SIGINT"));
await until("zap edit", () => fetch(`${api}/api/project`, { headers }).then((r) => r.ok, () => false));

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const context = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
const [link] = await (await fetch(`${api}/api/login-links`, { method: "POST", headers })).json();
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const page = await context.newPage();
page.on("pageerror", (e) => check("no page error", false, e.message));
let camera;
let frames = 0;
page.on("console", (m) => {
  const at = m.text().indexOf("[zap-probe] ");
  if (at < 0) return;
  const said = JSON.parse(m.text().slice(at + 12));
  if (said.frame?.view !== "diff") return;
  frames += 1;
  camera = said.camera;
});
async function open(query) {
  frames = 0;
  const start = Date.now();
  await page.goto(`${api}/?user=hand&probe=1&panel=compare&${query}`, { waitUntil: "load" });
  await until("a picture of the comparison", () => frames);
  await sleep(2500);
  return Date.now() - start;
}
const shot = (name) => page.screenshot({ path: join(out, `compare-${name}.png`) });
const press = async (key) => {
  await page.keyboard.press(key);
  await sleep(700);
};
/** Where things are in a window of this size; see the pictures. */
const at = JSON.parse(opt("at", "null")) ?? {
  row: [600, 714],
  placement: [600, 912],
  beside: [1107, 76],
  bom: [523, 138],
  nets: [474, 138],
};

try {
  await open("lang=en&theme=dark");
  await shot("overlay-dark");
  if (args.includes("--look")) process.exit(0);
  await page.mouse.click(...at.row);
  await press("Home");
  const first = String(camera);
  await shot("step-1");
  await press("ArrowDown");
  await press("ArrowDown");
  await shot("step-3");
  check("the picture goes along with the list", String(camera) !== first, `${first} then ${camera}`);
  // The part that lies elsewhere on the board: its row is the tenth.
  await page.mouse.click(...at.placement);
  await sleep(2500);
  await shot("board");
  await page.mouse.click(...at.beside);
  await sleep(2500);
  await shot("beside");
  await page.mouse.click(...at.bom);
  await sleep(700);
  await shot("bom");
  await page.mouse.click(...at.nets);
  await sleep(700);
  await shot("nets");
  await open("lang=zh&theme=light");
  await shot("overlay-light-zh");
} catch (error) {
  check("the script ran to its end", false, error.stack);
  await shot("failed");
}
await browser.close();
server.kill("SIGINT");
process.exit(failed ? 1 : 0);
