// Dimensions and the measure tool in headless Chrome: `zap edit --web` on a copy of examples/sensor-node.
//   1. the board shows the dimensions its layout states;
//   2. the measure tool: a hole by itself, two holes apart, a second measurement beside the pinned one, Escape;
//   3. nothing of it is written: the files and the revision of the design stay.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node measure.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes measure-*.png. Exit code 0 when every check passed.
import { spawn } from "node:child_process";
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
const out = resolve(opt("out", join(repo, "tmp/measure")));
const project = join(repo, "tmp/measure-work/sensor-node");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

mkdirSync(out, { recursive: true });
rmSync(project, { recursive: true, force: true });
cpSync(join(repo, "examples/sensor-node"), project, { recursive: true });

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
const headers = { authorization: "Bearer measure", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "measure", "--listen", `127.0.0.1:${port}`],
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
let orbit;
let received = 0;
page.on("websocket", (ws) => ws.on("framereceived", ({ payload }) => (received += payload.length)));
page.on("console", (m) => {
  const at = m.text().indexOf("[zap-probe] ");
  if (at < 0) return;
  const said = JSON.parse(m.text().slice(at + 12));
  if (said.frame) frame = said.frame;
  if (said.orbit) orbit = said.orbit;
});
async function open(query) {
  if (query.startsWith("view=3d")) {
    // The probe tells of the flat canvases only.
    await page.goto(`${api}/?user=hand&${query}`, { waitUntil: "load" });
    return sleep(15000);
  }
  frame = undefined;
  await page.goto(`${api}/?user=hand&probe=1&${query}`, { waitUntil: "load" });
  await until("a frame", () => frame);
  await sleep(2500);
}
const shot = (name) => page.screenshot({ path: join(out, `measure-${name}.png`) });
const files = ["src/main.zap", "src/main.pcb.zap"];
const texts = () => files.map((path) => readFileSync(join(project, path), "utf8")).join("\n");
const revision = async () => (await (await fetch(`${api}/q/nets`, { headers })).json()).revision;
const part = (name) =>
  until(`${name} on the board`, () => {
    const found = frame?.view === "board" && frame.anchors.find((a) => a.kind === "instance" && a.name === name);
    return found && { ...found };
  });
const click = async ({ x, y }) => {
  await page.mouse.move(x, y);
  await sleep(400);
  await page.mouse.click(x, y);
  await sleep(600);
};

try {
  await open("view=board&theme=dark&lang=en");
  await shot("dimensions");
  const before = { texts: texts(), revision: await revision() };
  const holes = [];
  for (const i of [0, 1, 3]) holes.push(await part(`hole[${i}]`));
  // The keyboard goes to the canvas with a click beside the board.
  await page.mouse.click(holes[0].x - 60, holes[0].y);
  await page.keyboard.press("h");
  await sleep(500);
  await page.mouse.move(holes[0].x, holes[0].y);
  await sleep(700);
  await shot("alone");
  await click(holes[0]);
  await page.mouse.move(holes[1].x, holes[1].y);
  await sleep(700);
  await shot("live");
  await click(holes[1]);
  await click(holes[0]);
  await click(holes[2]);
  await page.mouse.move(holes[0].x - 60, holes[0].y - 40);
  await sleep(700);
  await shot("pinned");
  check("no file changed", texts() === before.texts);
  const now = await revision();
  check("the design has the same revision", now === before.revision, `${before.revision}, ${now}`);
  await page.keyboard.press("Escape");
  await sleep(500);
  await shot("let-go");
  await open("view=board&theme=light&lang=zh");
  await shot("dimensions-light");
} finally {
  await browser.close();
  server.kill("SIGINT");
}
process.exit(failed ? 1 : 0);
