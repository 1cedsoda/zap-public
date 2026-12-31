// Layers and the overlay of the design rules in headless Chrome: `zap edit --web` on a copy of examples/sensor-node.
//   1. the single-layer mode by key, on the top and on the bottom; an agent switches it too;
//   2. sets of layers by keyboard: hidden in the panel, saved, shown again, still there after a reload, for the sheet too;
//   3. every edit tool on the board, by mouse and by keyboard, says while it edits what the edit would break, in the
//      single-layer mode;
//   4. nothing of it is written.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node layers.mjs [--zap BIN] [--ui DIR] [--out DIR] [--only sets|tools]
// Writes layers-*.png. Exit code 0 when every check passed.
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
const out = resolve(opt("out", join(repo, "tmp/layers")));
const only = opt("only");
const project = join(repo, "tmp/layers-work/sensor-node");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

mkdirSync(out, { recursive: true });
rmSync(project, { recursive: true, force: true });
cpSync(join(repo, "examples/sensor-node"), project, { recursive: true });
// The example's tracks have corners that hang on parts; one at a place of its own can be dragged.
const placed = join(project, "src/main.pcb.zap");
const corner = `let sensed = track([r_in.b, z_in.cathode], width: 0.2mm, clearance: 0.15mm, path: [
  node(id: "k", at: (46mm, 18mm)),
])
`;
writeFileSync(placed, `${readFileSync(placed, "utf8")}\n${corner}`);

let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
  if (!ok) failed = true;
}
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function until(what, test, ms = 60000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) {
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
const headers = { authorization: "Bearer layers", "x-zap-agent": "agent", "content-type": "application/json" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "layers", "--listen", `127.0.0.1:${port}`],
  { stdio: "ignore" },
);
process.on("exit", () => server.kill("SIGINT"));
await until("zap edit", () => fetch(`${api}/api/project`, { headers }).then((r) => r.ok, () => false));

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const context = await browser.newContext({ viewport: { width: 1500, height: 950 } });
const [link] = await (await fetch(`${api}/api/login-links`, { method: "POST", headers })).json();
const login = await context.newPage();
await login.goto(link, { waitUntil: "load" });
await login.close();
const page = await context.newPage();
page.on("pageerror", (e) => check("no page error", false, e.message));
let frame;
let stop;
const told = [];
page.on("console", (m) => {
  const at = m.text().indexOf("[zap-probe] ");
  if (at < 0) return;
  const said = JSON.parse(m.text().slice(at + 12));
  if (said.frame) frame = said.frame;
  if (said.broken) told.push(said.broken);
  if (said.stop) stop = said.stop;
});
async function open(query) {
  frame = undefined;
  await page.goto(`${api}/?user=hand&probe=1&${query}`, { waitUntil: "load" });
  await until("a frame", () => frame);
  await sleep(3000);
}
const shot = (name) => page.screenshot({ path: join(out, `layers-${name}.png`) });
const files = ["src/main.zap", "src/main.pcb.zap"];
const texts = () => files.map((path) => readFileSync(join(project, path), "utf8")).join("\n");
const query = async (name) => (await fetch(`${api}/q/${name}`, { headers })).json();
async function command(id, body = {}) {
  const answer = await fetch(`${api}/command/${id}`, {
    method: "POST",
    headers,
    body: JSON.stringify({ ...body, to: "hand" }),
  });
  const text = await answer.text();
  if (!answer.ok) check(`the agent's ${id}`, false, text.slice(0, 200));
  await sleep(500);
}
const press = async (key, times = 1) => {
  for (let i = 0; i < times; i++) await page.keyboard.press(key);
  await sleep(300);
};
async function palette(what) {
  await page.keyboard.press("Control+Shift+P");
  await sleep(400);
  await page.keyboard.type(what, { delay: 10 });
  await sleep(300);
  await page.keyboard.press("Enter");
  await sleep(500);
}
const anchor = (kind, name) =>
  until(`${kind} ${name}`, () => frame?.view === "board" && frame.anchors.find((a) => a.kind === kind && a.name === name));
// The window position of a place on the board in millimeters.
async function screen(x, y) {
  const a = await anchor("instance", "hole[0]");
  const b = await anchor("instance", "hole[3]");
  const scale = (b.x - a.x) / (b.wx - a.wx);
  return { x: a.x + (x * 1e6 - a.wx) * scale, y: a.y - (y * 1e6 - a.wy) * scale };
}
// The window position of a pad: the crosshair goes there.
async function pad(name) {
  stop = undefined;
  await command("board.go_to_copper", { pad: name });
  await until(`the pad ${name}`, () => stop?.name === name, 10000);
  await sleep(500);
  return screen(stop.wx / 1e6, stop.wy / 1e6);
}
const move = async ({ x, y }, steps = 6) => {
  await page.mouse.move(x, y, { steps });
  await sleep(200);
};
const click = async (at) => {
  await move(at);
  await page.mouse.click(at.x, at.y);
  await sleep(400);
};
// What the rules say of what is in hand now, and how long that took from here.
async function judged(what, wanted, ms = 60000) {
  const from = Date.now();
  const broken = await until(`what the rules say of ${what}`, () => told.find(wanted), ms).catch(() => undefined);
  const codes = [...new Set(broken?.markers)].join(", ");
  check(what, broken !== undefined, broken ? `${codes || broken.refused || "breaks nothing"}, ${Date.now() - from} ms` : JSON.stringify(told.slice(-3)));
  await sleep(300);
}
const breaks = (b) => b.markers.length > 0;
const kept = () =>
  page.evaluate(() => Object.values(localStorage).map((v) => v).filter((v) => v.includes("layer_sets")).join("\n"));

try {
  const before = texts();
  const revision = (await query("nets")).revision;

  if (only !== "tools") {
    await open("view=board&theme=dark&lang=en&panel=layers");
    await shot("all");
    const hole = await anchor("instance", "hole[0]");
    const beside = { x: hole.x - 60, y: hole.y };
    await page.mouse.click(beside.x, beside.y);
    await press("Shift+S");
    await sleep(500);
    await shot("single-top");
    await press("v");
    await sleep(500);
    await shot("single-bottom");
    await press("Shift+L");
    await shot("menu-empty");
    await press("Escape");
    await palette("Save the Layers Shown");
    await page.keyboard.type("Bottom alone", { delay: 10 });
    await shot("prompt");
    await press("Enter");
    await sleep(500);
    check("the set is kept", (await until("the saved window", kept, 10000).catch(() => "")).includes("Bottom alone"));
    await command("board.single_layer", { on: false });
    await command("view.show_layers", { layers: ["L1", "L2", "Outline"] });
    await shot("agent-three");
    await command("view.save_layer_set", { name: "Copper" });
    await page.mouse.click(beside.x, beside.y);
    await press("Shift+L");
    await shot("menu");
    await press("Escape");
    // The sheet has sets of its own.
    await press("Alt+1");
    await sleep(1500);
    await command("view.show_layers", { layers: ["symbols", "pins", "wires"] });
    await command("view.save_layer_set", { name: "Without words" });
    await shot("sheet");

    await open("view=board&theme=light&lang=zh&panel=layers");
    await shot("zh-again");
    await page.mouse.click(beside.x, beside.y);
    await press("Shift+L");
    await shot("zh-menu");
    await press("Enter");
    await sleep(500);
    await shot("zh-set");
    await command("view.remove_layer_set", { name: "Copper" });
    await command("view.layer_set", { name: "Nothing" });
    await shot("zh-unknown");
    await until("the set to go", async () => !(await kept()).includes("Copper"), 10000).then(
      () => check("a removed set is gone from the saved window", true),
      () => check("a removed set is gone from the saved window", false),
    );
  }


  if (only !== "sets") {
    await open("view=board&theme=dark&lang=en");
    await command("board.single_layer", { on: true });
    await command("board.layer", { layer: "top" });
    // A part by mouse: onto its neighbour, and off the board's parts again.
    const part = await anchor("instance", "r_cc2");
    const pull = async (x, y) => move(await screen(x, y), 12);
    told.length = 0;
    await move(part);
    await page.mouse.down();
    await pull(17, 11);
    await judged("a part dragged onto another by mouse", breaks);
    await shot("part");
    told.length = 0;
    await pull(15, 5);
    await judged("the part dragged on to a free place", (b) => !b.markers.includes("drc.courtyard_overlap"));
    await shot("part-free");
    await press("Escape");
    await page.mouse.up();
    // The same by keyboard.
    await palette("Go to the Net or Pad");
    await page.keyboard.type("r_cc2.a", { delay: 10 });
    await press("Enter");
    await sleep(700);
    told.length = 0;
    await press("g");
    await press("Shift+ArrowRight", 6);
    await judged("a part carried by keyboard", breaks);
    await shot("part-keys");
    await press("Escape");
    await press("Escape");
    // A corner of a stated track.
    const layout = (await query("layout")).result;
    const { nodes } = layout.items.tracks.find((t) => t.name === "sensed");
    const node = nodes.find((n) => n.name === "k").at.map((v) => v / 1e6);
    told.length = 0;
    await move(await screen(...node));
    await page.mouse.down();
    await pull(48.3, 20.2);
    await judged("the corner of a track dragged onto a pad", breaks);
    await shot("node");
    await press("Escape");
    await page.mouse.up();
    // A zone, as a rectangle and by corners, by mouse and by keyboard.
    await command("board.zone");
    told.length = 0;
    await move(await screen(20, 3));
    await page.mouse.down();
    await pull(30, 9);
    await judged("a zone drawn as a rectangle", () => true);
    await shot("zone");
    await page.mouse.up();
    await sleep(500);
    await shot("zone-net");
    await press("Escape");
    await press("Escape");
    await command("board.zone");
    told.length = 0;
    for (const [x, y] of [[20, 3], [30, 3], [30, 9]]) await click(await screen(x, y));
    await pull(20, 9);
    await judged("a zone drawn by its corners", () => true);
    await press("Escape");
    // Near: the part, then over the pad.
    await command("board.near");
    await click(await anchor("instance", "r_cc2"));
    told.length = 0;
    await move(await screen(22.8, 20.95));
    await judged("a part held to a pad", () => true);
    await shot("near");
    await press("Escape");
    // The routing tools say it with what they show of the track.
    await command("board.route_mode", { mode: "highlight" });
    await command("board.route");
    await click(await pad("r_cc1.a"));
    told.length = 0;
    await pull(31, 29);
    await judged("a track laid across others", breaks);
    await shot("route");
    await press("Escape");
    await press("Escape");
    await command("board.multi_route");
    await click(await pad("r_cc1.a"));
    await click(await pad("r_cc2.a"));
    told.length = 0;
    await pull(31, 20);
    await judged("several tracks laid across others", breaks);
    await shot("multi");
    await press("Escape");
    await press("Escape");
    await command("board.drag");
    const track = await screen(...node);
    told.length = 0;
    await move(track);
    await page.mouse.down();
    await pull(48.3, 20.2);
    await sleep(1500);
    await judged("a track dragged through others", breaks);
    await shot("drag");
    await press("Escape");
    await page.mouse.up();
    for (const tool of ["tune", "gloss"]) {
      await command(`board.${tool}`);
      if (tool === "tune") await command("board.tune_length", { length: "60mm" });
      told.length = 0;
      await click(track);
      await sleep(2500);
      await shot(tool);
      await judged(`a track in the ${tool} tool`, () => true, 5000);
      await press("Escape");
      await press("Escape");
    }
  }
  check("no file changed", texts() === before);
  const now = (await query("nets")).revision;
  check("the design has the same revision", now === revision, `${revision}, ${now}`);
} finally {
  await browser.close();
  server.kill("SIGINT");
}
process.exit(failed ? 1 : 0);
