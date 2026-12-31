// A project of language 0.4 from end to end in headless Chrome: `zap edit --web` on a copy of examples/sensor-node.
//   1. a value is changed in the inspector: one line of the source, and undo takes it back;
//   2. a part is moved on the board: one line of the layout, and undo takes it back;
//   3. a part is moved into another one: a finding, the bodies marked in 3D, gone after undo;
//   4. 2D has no bodies; 3D gets them once, shows an edit made after that, and 2D is as before;
//   5. documentation is generated and shown as pages, and comes down as a PDF;
//   6. the quote panel says what the boards cost, in both languages.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node sensor-node.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Writes sensor-node-*.png. Exit code 0 when every check passed.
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
const out = resolve(opt("out", join(repo, "tmp/sensor-node")));
const project = join(repo, "tmp/sensor-node-work/sensor-node");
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
const headers = { authorization: "Bearer sensor-node", "x-zap-agent": "reader" };
const server = spawn(
  zap,
  ["edit", project, "--web", "--ui", ui, "--no-open", "--token", "sensor-node", "--listen", `127.0.0.1:${port}`],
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
const shot = (name) => page.screenshot({ path: join(out, `sensor-node-${name}.png`) });
const text = (path) => readFileSync(join(project, path), "utf8");
const query = async (name) => (await fetch(`${api}/q/${name}`, { headers })).json();
// The rules follow a change a moment later.
const findings = () =>
  until("the findings", async () => {
    const answer = await query("findings");
    return answer.current && answer.result.items;
  });
function difference(before, after) {
  const [a, b] = [before.split("\n"), after.split("\n")];
  return [
    ...a.filter((l) => !b.includes(l)).map((l) => `-${l.trim()}`),
    ...b.filter((l) => !a.includes(l)).map((l) => `+${l.trim()}`),
  ];
}
const written = (path, before) => until(`a change of ${path}`, () => text(path) !== before && text(path));
// The button in the title bar: a field may have the keyboard, and undoes what was typed into it.
async function undo(what, path, before) {
  await page.mouse.click(378, 14);
  await until(`undo of ${what}`, () => text(path) === before).then(
    () => check(`${what}: undo`, true),
    () => check(`${what}: undo`, false, difference(before, text(path)).join(" ")),
  );
}
const part = (name) =>
  until(`${name} on the board`, () => {
    const found = frame?.view === "board" && frame.anchors.find((a) => a.kind === "instance" && a.name === name);
    return found && { ...found };
  });
async function drag(from, to) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= 12; i++) {
    await page.mouse.move(from.x + ((to.x - from.x) * i) / 12, from.y + ((to.y - from.y) * i) / 12);
    await sleep(40);
  }
  await page.mouse.up();
}

const [main, pcb] = ["src/main.zap", "src/main.pcb.zap"];
try {
  await open("view=board&select=r_in");
  const start = (await findings()).summary;
  check("the project opens without errors and warnings", start.errors + start.warnings === 0, JSON.stringify(start));

  // The field of the first parameter, `value`.
  const source = text(main);
  await page.mouse.click(1322, 345);
  await page.keyboard.press("Control+A");
  await page.keyboard.type("1.2kΩ ± 1%", { delay: 20 });
  await page.keyboard.press("Enter");
  const valued = difference(source, await written(main, source));
  check(
    "a value in the inspector changes one line",
    valued.length === 2 && valued[1].includes("let r_in = Resistor(value: 1.2kΩ ± 1%,"),
    valued.join(" "),
  );
  await sleep(1500);
  await shot("value");
  await undo("the value", main, source);

  await open("view=board");
  const layout = text(pcb);
  let from = await part("r_in");
  await drag(from, { x: from.x - 30, y: from.y + 60 });
  const moved = difference(layout, await written(pcb, layout));
  check(
    "a part moved on the board changes one line",
    moved.length === 2 && moved.every((l) => l.includes("place(r_in,")),
    moved.join(" "),
  );
  await sleep(1500);
  await shot("moved");
  await undo("the move", pcb, layout);

  await open("view=board");
  from = await part("r_in");
  // Middle onto middle, by the pads: a part may be picked anywhere on its courtyard.
  const middle = (name) => {
    const pads = frame.anchors.filter((a) => a.kind === "pad" && a.name.startsWith(`${name}.`));
    const mean = (axis) => pads.reduce((sum, p) => sum + p[axis], 0) / pads.length;
    return { x: mean("x"), y: mean("y") };
  };
  const [here, there] = [middle("r_in"), middle("z_in")];
  await drag(from, { x: from.x + there.x - here.x, y: from.y + there.y - here.y });
  await written(pcb, layout);
  const found = (await findings()).findings.filter((f) => f.severity !== "info").map((f) => `${f.code} ${f.message}`);
  check("a part in another one is a finding", found.some((f) => f.startsWith("mech.collision") && f.includes("r_in") && f.includes("z_in")), found.join("; "));
  await open("view=3d&panel=findings");
  await shot("collision");
  await undo("the collision", pcb, layout);
  const after = (await findings()).summary;
  check("the findings are gone after undo", after.errors + after.warnings === 0, JSON.stringify(after));

  received = 0;
  orbit = undefined;
  await open("view=board");
  const flat = received;
  await shot("2d");
  await page.keyboard.press("Alt+3");
  await until("a frame in 3D", () => orbit);
  await until("the bodies", () => orbit?.solids);
  const solid = received - flat;
  await sleep(2500);
  await shot("3d");
  check("3D gets the bodies when it opens", solid > 100000, `2D ${flat} bytes, 3D ${solid} more`);
  // An edit from elsewhere, while 3D is open.
  const drawn = orbit.at_ms;
  writeFileSync(join(project, pcb), layout.replace(/^(\s*place\(r_in,.*)$/m, "// $1"));
  await until("a frame after the edit", () => orbit.at_ms > drawn);
  await sleep(4000);
  await shot("3d-edited");
  writeFileSync(join(project, pcb), layout);
  await sleep(4000);
  frame = undefined;
  await page.keyboard.press("Alt+3");
  await until("a frame in 2D", () => frame);
  await shot("2d-again");
  const before = received;
  orbit = undefined;
  await page.keyboard.press("Alt+3");
  await until("a frame in 3D again", () => orbit);
  check("3D is there at once the second time", orbit.solids && received - before < 20000, `${received - before} bytes`);
  await shot("3d-again");
  await open("view=board&palette=Generate");
  await page.keyboard.press("Enter");
  await sleep(1000);
  await page.keyboard.press("Enter");
  await until("the document", () => {
    try {
      return text("docs/review-Proto.typ");
    } catch {
      return false;
    }
  });
  await sleep(15000);
  await shot("document");
  // Down to the pages with the drawings.
  await page.mouse.move(680, 500);
  for (let i = 2; i <= 5; i++) {
    await page.mouse.wheel(0, 800);
    await sleep(2500);
    await shot(`document-${i}`);
  }
  // The button at the end of the toolbar of the pages.
  const [pdf] = await Promise.all([page.waitForEvent("download", { timeout: 60000 }), page.mouse.click(466, 74)]);
  const bytes = readFileSync(await pdf.path());
  check(
    "the document comes down as a PDF",
    bytes.subarray(0, 5).toString() === "%PDF-" && bytes.length > 50000,
    `${pdf.suggestedFilename()}, ${bytes.length} bytes`,
  );

  await open("view=board&panel=quote&lang=zh");
  await shot("quote-zh");
  await open("view=board&panel=quote&lang=en");
  await shot("quote");
  const { items, ...rest } = (await query("quote")).result;
  check("there is a quote", JSON.stringify(items ?? rest).includes("Jlcpcb"), JSON.stringify(items ?? rest).slice(0, 200));
} catch (error) {
  check("the run", false, String(error.stack ?? error));
  await shot("failure");
}
await browser.close();
process.exit(failed ? 1 : 0);
