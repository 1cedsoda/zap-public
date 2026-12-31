// The tests panel and the waveform viewer in headless Chrome: `zap edit --web` on a copy of examples/sensor-node.
//   1. an agent puts a probe on `usb.vcc`: the panel opens, the start-up test runs, its curves and limits show;
//   2. the cursor reads the voltages, the zoom shows less time;
//   3. the curves as a tab of the centre, the second run of the test, in the light theme;
//   4. the same in Chinese;
//   5. a person clicks a wire and puts a probe on it with the button of the toolbar;
//   6. a limit that does not hold shows as failed on the curve.
// Usage: ZAP_NGSPICE=<ngspice> PW_DIR=<dir with node_modules/playwright-core> node tests-panel.mjs [--zap BIN]
// [--ui DIR] [--out DIR]. Writes tests-*.png. Exit code 0 when every check passed; the pictures are for the eye.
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
const out = resolve(opt("out", join(repo, "tmp/tests-panel")));
const project = join(repo, "tmp/tests-panel-work/sensor-node");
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
async function until(what, test, ms = 120000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) {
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
const headers = { authorization: "Bearer tests-panel", "x-zap-agent": "tester" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "tests-panel", "--listen", `127.0.0.1:${port}`],
  { stdio: "ignore" },
);
process.on("exit", () => server.kill("SIGINT"));
await until("zap edit", () => fetch(`${api}/api/project`, { headers }).then((r) => r.ok, () => false));

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const context = await browser.newContext({ viewport: { width: 1500, height: 1000 } });
const [link] = await (await fetch(`${api}/api/login-links`, { method: "POST", headers })).json();
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const page = await context.newPage();
page.on("pageerror", (e) => check("no page error", false, e.message));

const shot = (name) => page.screenshot({ path: join(out, `tests-${name}.png`) });
async function open(query) {
  await page.goto(`${api}/?user=hand&${query}`, { waitUntil: "load" });
  await sleep(9000);
}
async function ask(path, body) {
  const sent = { method: "POST", body: JSON.stringify(body) };
  const answer = await fetch(`${api}${path}`, {
    headers: { ...headers, "content-type": "application/json" },
    ...(body && sent),
  });
  const text = await answer.text();
  if (!answer.ok) throw new Error(`${path}: ${answer.status} ${text}`);
  return JSON.parse(text);
}
const command = (id, args = {}) => ask(`/command/${id}`, { ...args, to: "hand" });
const tests = async (probes) => (await ask(`/q/tests?probes=${probes.join(",")}`)).result.items;

try {
  await open("view=schematic&lang=en");
  // As the sheet names what the test calls `v3`.
  await command("design.probe", { net: "rail.vcc", on: true });await command("design.probe", { net: "usb.vcc", on: true });
  const report = await tests(["usb.vcc"]);
  const runs = report.tests[0].runs;
  check("the start-up test passed", report.summary.passed === 1 && runs.length === 2, JSON.stringify(report.summary));
  const nominal = runs[0].waves.filter((w) => !w.kind);
    const nets = nominal.map((w) => w.net).join(" ");
    const corners = runs[0].waves.filter((w) => w.kind).map((w) => w.kind).join(" ");
    check("the worst corners have their curves", corners === "highest lowest highest", corners);
  check("the probed net has a curve beside the asserted one", nets === "v3 usb.vcc", nets);
  const marks = runs[0].assertions.map((a) => a.marks.length).join(" ");
  check("each assertion is marked on a curve", marks === "1 1 1", marks);
  await sleep(4000);
  await shot("panel");

  await command("view.waves");
  await sleep(1500);
  await page.mouse.move(700, 400);
  await sleep(500);
  await shot("cursor");
  for (let i = 0; i < 4; i++) await page.mouse.wheel(0, -100);
  await sleep(500);
  await shot("zoom");

  await command("view.waves", { run: 2 });
  await command("view.toggle_theme");
  await sleep(1500);
  await shot("light");

  await open("view=schematic&lang=zh");
  await command("design.probe", { net: "usb.vcc", on: true });
  await tests(["usb.vcc"]);
  await sleep(4000);
  await shot("zh");

  // By hand: a click on the wire of `sense`, then the button in the toolbar.
    await command("design.clear_probes");
    await open("view=schematic&lang=en");
    await page.mouse.click(1000, 621);
    await sleep(1500);
    await page.mouse.click(447, 74);
    await sleep(12000);
    await shot("hand");
  const main = join(project, "src/main.zap");
  const source = readFileSync(main, "utf8");
  writeFileSync(main, source.replace("r.v(v3).max) <= 3.6V", "r.v(v3).max) <= 3.2V"));
  await until("the failure", async () => (await tests(["usb.vcc"])).summary.failed === 1);
  await sleep(4000);
  await open("view=schematic&lang=en");
  await command("design.probe", { net: "usb.vcc", on: true });
  await sleep(4000);
  await shot("failed");

  // Samples: their range as a band, and the first that is against the assertion.
  writeFileSync(
    main,
    source.replace(/^test Startup[^]*?^}/m, (own) =>
      own
        .replace("[500µs, 2ms]", "[500µs]")
        .replace(/ {2}assert[^]*/, "  plan(samples: 30, seed: 7)\n  assert r.v(v3).max <= 3.33V\n}"),
    ),
  );
  await until("the samples", async () => (await tests(["usb.vcc"])).tests[0].runs[0].samples === 30);
  await command("view.waves");
  await sleep(3000);
  await shot("samples");
  await open("view=schematic&lang=zh");
  await command("design.probe", { net: "usb.vcc", on: true });
  await sleep(4000);
  // What the simulation takes for granted.
  await page.mouse.click(1283, 650);
  await sleep(1000);
  await shot("samples-zh");
} catch (e) {
  check("the run", false, e.stack);
  await shot("broken").catch(() => {});
}
await browser.close();
server.kill("SIGINT");
process.exit(failed ? 1 : 0);
