// How long the change from 2D to 3D takes in the browser, where the bodies of the board come only then: until the first
// frame in 3D (the flat layers) and until the one with the bodies. Each round loads the page anew. Between them the page
// draws, and headless Chrome does so on the processor.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node switch-3d.mjs <project> [--rounds N] [--zap BIN] [--ui DIR]
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const [project, ...args] = process.argv.slice(2);
const opt = (name, fallback) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : fallback);
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function until(what, test, ms = 300000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(20)) {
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
const headers = { authorization: "Bearer switch", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", resolve(project), "--web", "--ui", ui, "--no-open", "--token", "switch", "--listen", `127.0.0.1:${port}`],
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

const rounds = [];
for (let i = 0; i < Number(opt("rounds", "15")) + 1; i++) {
  const page = await context.newPage();
  let bytes = 0;
  const said = {};
  page.on("websocket", (ws) => ws.on("framereceived", ({ payload }) => (bytes += payload.length)));
  page.on("console", (m) => {
    const at = m.text().indexOf("[zap-probe] ");
    if (at < 0) return;
    const line = JSON.parse(m.text().slice(at + 12));
    if (line.frame) said.plan = line.at_ms;
    if (line.to_3d) said.start = line.to_3d.at_ms;
    if (line.orbit) said[line.orbit.solids ? "bodies" : "flat"] ??= line.orbit.at_ms;
  });
  await page.goto(`${api}/?user=hand&probe=1&view=board`, { waitUntil: "load" });
  // The first round waits for the board to be laid out; the others find it so.
  await until("a frame", () => said.plan);
  await sleep(i === 0 ? 20000 : 3000);
  const flat = bytes;
  await page.keyboard.press("Alt+3");
  await until("the bodies", () => said.bodies);
  if (i > 0) {
    const first = (said.flat ?? said.bodies) - said.start;
    rounds.push({ opened: said.plan, first, bodies: said.bodies - said.start, flat, solid: bytes - flat });
  }
  await page.close();
}
const median = (key) => rounds.map((r) => r[key]).sort((a, b) => a - b)[Math.floor(rounds.length / 2)];
const worst = (key) => Math.max(...rounds.map((r) => r[key]));
console.log(`${project}, ${rounds.length} rounds, median (worst)`);
console.log(`  3D shows the flat layers after ${median("first").toFixed(0)} ms (${worst("first").toFixed(0)})`);
console.log(`  3D shows the bodies after      ${median("bodies").toFixed(0)} ms (${worst("bodies").toFixed(0)})`);
console.log(`  received for 2D ${(median("flat") / 1e6).toFixed(2)} MB, for 3D ${(median("solid") / 1e6).toFixed(2)} MB more`);
await browser.close();
process.exit(0);
