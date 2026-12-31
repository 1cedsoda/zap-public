// The routing tools on a copy of examples/sensor-node, by mouse and by keyboard, in
// zap-desktop on X11 or in headless Chrome: a picture of every tool at work, what each writes into the source, that
// undo takes it back, and how long the pointer waits for its preview.
// Usage: DISPLAY=:N node routing.mjs desktop <zap-desktop binary> <project copy> <out dir>
//        PW_DIR=<dir with node_modules/playwright-core> node routing.mjs web <login link> <project copy> <out dir>
// `desktop` needs an X server without a window manager (Xvfb), xdotool and ffmpeg; `web` a running
// `zap edit <project copy> --web`. Exit code 0 when every check passed.
import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const [program, target, project, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const pcb = `${project}/src/main.pcb.zap`;
const text = () => readFileSync(pcb, "utf8");
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${detail}`}`);
  if (!ok) failed = true;
}

let frame;
let waits = [];

// The copper the keyboard went to.
const stops = [];
// Every frame since the drag began: what drawing alone costs on this machine.
let frames = [];
function probe(line) {
  const at = line.indexOf("[zap-probe] ");
  if (at < 0) return;
  const said = JSON.parse(line.slice(at + 12));
  if (said.frame?.view === "board") {
    frame = said;
    frames.push(said);
  }
  if (said.preview_ms !== undefined) waits.push(said);

  if (said.stop) stops.push(said.stop);
}

// ---- the two programs, driven alike; keys are named as xdotool names them ---------------------------------------
async function desktop() {
  const x = (...args) => execFileSync("xdotool", args.map(String)).toString().trim();
  const app = spawn(target, [project, "--no-listen", "--view", "board", "--probe", "1", "--user", "hand"], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  let rest = "";
  app.stdout.on("data", (chunk) => {
    const lines = (rest + chunk).split("\n");
    rest = lines.pop();
    lines.forEach(probe);
  });
  app.stderr.on("data", (d) => process.env.VERBOSE && process.stderr.write(d));
  process.on("exit", () => app.kill());
  return {
    name: "x11",
    ready: async () => void x("windowfocus", x("search", "--name", "ZapDesigner").split("\n")[0]),
    move: async (px, py) => void x("mousemove", px, py),
    down: async () => void x("mousedown", 1),
    up: async () => void x("mouseup", 1),
    zoomIn: async () => void x("click", 4),
    key: async (key) => void x("key", key),
    type: async (what) => void x("type", "--delay", 40, what),
    shot: async (path) =>
      void execFileSync("ffmpeg", [
        "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", "1400x900", "-i", process.env.DISPLAY,
        "-frames:v", "1", path,
      ]),
    close: async () => void app.kill(),
  };
}
async function web() {
  const { chromium } = createRequire(process.env.PW_DIR + "/")("playwright-core");
  const browser = await chromium.launch({
    executablePath: "/usr/bin/google-chrome",
    headless: true,
    args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
  });
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  // The link works once: it logs the whole context in.
  const login = await context.newPage();
  await login.goto(target, { waitUntil: "load" });
  await login.close();
  const page = await context.newPage();
  page.on("pageerror", (e) => check("no page error", false, e.message));
  page.on("console", (m) => probe(m.text()));
  await page.goto(`${target.split("?")[0]}?user=hand&probe=1`, { waitUntil: "load" });
  await sleep(8000);
  await page.keyboard.press("Alt+2");
  const names = { ctrl: "Control", shift: "Shift", alt: "Alt", Return: "Enter", space: "Space" };
  for (const side of ["Left", "Right", "Up", "Down"]) names[side] = `Arrow${side}`;
  const named = (key) => key.split("+").map((part) => names[part] ?? part).join("+");
  return {
    name: "web",
    ready: async () => {},
    move: (px, py) => page.mouse.move(px, py),
    down: () => page.mouse.down(),
    up: () => page.mouse.up(),
    zoomIn: () => page.mouse.wheel(0, -60),
    key: (key) => page.keyboard.press(named(key)),
    type: (what) => page.keyboard.type(what, { delay: 40 }),
    shot: (path) => page.screenshot({ path }),
    close: () => browser.close(),
  };
}
const app = await (program === "web" ? web() : desktop());

const screen = (mx, my) => {
  const [cx, cy, nm] = frame.camera;
  const [left, top, w, h] = frame.canvas;
  return [Math.round(left + w / 2 + (mx * 1e6 - cx) / nm), Math.round(top + h / 2 - (my * 1e6 - cy) / nm)];
};
const pad = (name) => {
  const found = frame.frame.anchors.find((a) => a.kind === "pad" && a.name === name);
  if (!found) throw new Error(`no pad ${name}`);
  return [found.wx / 1e6, found.wy / 1e6];
};
async function move(mx, my) {
  const [px, py] = screen(mx, my);
  const [left, top, w, h] = frame.canvas;
  if (px < left || py < top || px >= left + w || py >= top + h) throw new Error(`${mx}, ${my} is out of sight`);
  await app.move(px, py);
}
async function key(...keys) {
  for (const k of keys) await app.key(k);
  await sleep(500);
}
async function glide([ax, ay], [bx, by], steps = 20) {
  for (let i = 1; i <= steps; i++) {
    await move(ax + ((bx - ax) * i) / steps, ay + ((by - ay) * i) / steps);
    await sleep(40);
  }
  await sleep(500);
}
async function press() {
  await sleep(200);
  await app.down();
  await app.up();
  await sleep(500);
}
async function click(mx, my) {
  await move(mx, my);
  await press();
}
const shot = (name) => app.shot(`${out}/w104-${app.name}-${name}.png`);
/** The lines that are not in both texts. */
function difference(before, after) {
  const [a, b] = [before.split("\n"), after.split("\n")];
  return [
    ...a.filter((l) => !b.includes(l)).map((l) => `-${l}`),
    ...b.filter((l) => !a.includes(l)).map((l) => `+${l}`),
  ].join("\n");
}
async function changed(before, ms = 15000) {
  for (let i = 0; i < ms / 100 && text() === before; i++) await sleep(100);
  await sleep(1500);
  return text();
}
const written = [];
/** Checks that what was just done changed the source as `expected`, and that one undo takes it back. */
async function writes(name, before, expected) {
  const after = await changed(before);
  const diff = difference(before, after);
  written.push(`## ${name}\n${diff}\n`);
  check(`${name} writes`, expected.test(diff), diff || "nothing");
  await shot(`${name}-after`);
  if (after === before) return;
  await key("ctrl+z");
  const back = await changed(after);
  check(`${name}: undo`, back === before, difference(before, back));
}
/** Takes the crosshair to a place by its steps of 0.1 mm; the first press shows it in the middle of the view. */
async function crosshair(mx, my) {
  await key("Right");
  const step = 1e5;
  const [cx, cy] = frame.camera.map((v) => Math.floor((v + step / 2) / step));
  const go = async (steps, forth, back) => {
    const name = steps < 0 ? back : forth;
    const n = Math.abs(steps);
    for (let i = 0; i < Math.floor(n / 10); i++) await app.key(`shift+${name}`);
    for (let i = 0; i < n % 10; i++) await app.key(name);
    await sleep(300);
  };
  await go(Math.round((mx * 1e6) / step) - cx, "Right", "Left");
  await go(Math.round((my * 1e6) / step) - cy, "Up", "Down");
}

for (let i = 0; i < 360 && !frame; i++) await sleep(250);
if (!frame) {
  console.log("FAIL no frame");
  await app.close();
  process.exit(1);
}
/** Goes by `k` from copper to copper until the crosshair stands on `name`; the nearest come first. */
async function walkTo(k, name, most = 40) {
  for (let i = 0; i < most; i++) {
    const before = stops.length;
    await app.key(k);
    for (let t = 0; t < 40 && stops.length === before; t++) await sleep(50);
    if (stops.length > before && stops.at(-1).name === name) return sleep(300);
  }
  check(`${k} goes to ${name}`, false, stops.slice(-most).map((s) => s.name).join(", "));
}
/** Goes to the net or pad of this name by the palette. */
async function goTo(kind, name) {
  const before = stops.length;
  await key("j");
  await app.type(`${kind} ${name}`);
  await sleep(300);
  await key("Return");
  const at = stops.at(-1);
  check(`j goes to ${kind} ${name}`, stops.length > before && at.kind === kind && at.name === name, JSON.stringify(at));
}
/** Every tool from choosing the copper to the written source, with a mouse that cannot be used. */
async function byKeyboardAlone(start) {
  const mouse = ["move", "down", "up", "zoomIn"].map((name) => [name, app[name]]);
  for (const [name] of mouse) {
    app[name] = () => {
      throw new Error(`the mouse was used: ${name}`);
    };
  }
  await key("alt+2");

  await key("t");
  await shot("keys-hint");
  await goTo("pad", "r_sda.b");
  await key("space", "shift+Left", "shift+Left", "space", "space");
  await writes("keys-route", start, /\+.*track\(\[r_sda\.b\]/);
  await key("Escape", "Escape");

  await key("m");
  await goTo("pad", "r_sda.b");
  await key("space");
  await walkTo("p", "r_scl.b");
  await key("space");
  await key("shift+Left", "shift+Left");
  await shot("keys-multi");
  await key("space", "space");
  await writes("keys-multi", start, /\+bundle\(\[/);
  await key("Escape", "Escape");

  await key("d");
  await goTo("pad", "r_scl.b");
  await walkTo("c", "bus.scl");
  // Across the track, which leaves the pad downwards.
  await key("g", "Left", "Left", "Left", "Left", "Left");
  await shot("keys-drag");
  await key("g");
  await writes("keys-drag", start, /\+let \w+ = track\(/);
  await key("Escape", "Escape");

  await key("u", "l", "End", "Return");
  await sleep(2000);
  await app.type("40mm");
  await sleep(300);
  await key("Return");
  await goTo("net", "bus.scl");
  await key("space");
  await sleep(1000);
  await shot("keys-tune");
  await key("Return");
  await writes("keys-tune", start, /\+tune\(.*to: 40mm/);
  await key("Escape", "Escape");

  // Two nets selected first, the second one added to the first.
  await goTo("net", "bus.scl");
  await key("space");
  await walkTo("n", "bus.sda");
  await key("shift+space");
  const before = stops.at(-2);
  await key("shift+n");
  check("shift+n goes back", stops.at(-1).name === before.name, stops.at(-1).name);
  await shot("keys-select");
  await key("u");
  await sleep(1000);
  await key("Return");
  await writes("keys-tune-selected", start, /\+tune\([\s\S]*scl_track[\s\S]*sda_track/);
  await key("Escape", "Escape");

  // A line with a detour, which gloss then takes out.
  await key("t");
  await goTo("pad", "r_sda.b");
  await key("space", "shift+Up", "shift+Up", "shift+Up", "shift+Up", "space");
  await key("shift+Left", "shift+Left", "space", "shift+Down", "shift+Down", "space", "space");
  const crooked = await changed(start);
  check("keys-gloss: a line to work on", /track\(\[r_sda\.b\]/.test(difference(start, crooked)));
  await key("Escape", "Escape");
  await key("s");
  await walkTo("c", "bus.sda");
  await key("space");
  await sleep(1000);
  await shot("keys-gloss");
  await key("Return");
  await writes("keys-gloss", crooked, /\+let sda_track_1 = track\(/);
  await key("Escape", "Escape", "ctrl+z");
  check("keys-gloss: the line is undone as well", (await changed(text())) === start);

  // Nothing selected and the whole board in sight, as at the start.
  await key("Escape", "Escape", "alt+0");
  await sleep(1500);
  for (const [name, use] of mouse) app[name] = use;
}
await app.ready();
await sleep(8000);
const start = text();
await byKeyboardAlone(start);
// Beside the board: the canvas has the keyboard and nothing is selected.
await app.move(...screen(30, -1.5));
await press();
// What the tools work on, from 38.3, 14.5 up to 44, 29, stays in sight when the view grows about this place.
await move(42, 14);
for (let i = 0; i < 3; i++) {
  await app.zoomIn();
  await sleep(300);
}
await sleep(1500);
const sda = pad("r_sda.b");
const scl = pad("r_scl.b");
// On a straight stretch of the router's copper of bus.scl.
const SCL = [38.3, 15.7];

// A track from a pad, a corner, a via, and its end in the open.
await key("t");
await click(...sda);
await glide(sda, [44, 24]);
await shot("route-shove");
await press();
await glide([44, 24], [42.5, 24.5], 8);
await key("v");
await glide([42.5, 24.5], [40.5, 26], 10);
await shot("route-via");
await key("Return");
await writes("route", start, /\+.*track\(\[r_sda\.b\][\s\S]*via\(id/);
await key("Escape", "Escape");

// The other modes, by the menu.
await key("t");
await click(...sda);
await key("o");
await shot("mode-menu");
await key("End", "Return");
await glide(sda, [44, 22]);
await shot("route-highlight");
await key("Escape", "Escape");
await key("t", "o");
await key("Home", "Down", "Return");
await key("Escape", "Escape");

// Two lines side by side.
await key("m");
await click(...sda);
await click(...scl);
await glide(scl, [43, 24]);
await shot("multi");
await key("Return");
await writes("multi", start, /\+bundle\(\[/);
await key("Escape", "Escape");

// Copper of the router is dragged, the lines in its way give way.
await key("d");
await move(...SCL);
await sleep(300);
[waits, frames] = [[], []];
await app.down();
await glide(SCL, [38.3, 15.2], 50);
await glide([38.3, 15.2], [38.6, 14.9], 50);
await glide([38.6, 14.9], [38.3, 15.2], 50);
await shot("drag-during");
await app.up();
const [dragged, drawn] = [waits, frames];
await writes("drag", start, /\+let \w+ = track\(/);

// The same by keyboard alone: the crosshair goes there, takes hold, moves and lets go.
await crosshair(...SCL);
await key("g");
await key("Down", "Down", "Down", "Down", "Down");
await shot("keyboard-drag");
await key("g");
await writes("keyboard-drag", start, /\+let \w+ = track\(/);
await key("Escape", "Escape");

// And a track: a click with space on the pad, a corner, and a second click there ends it.
await key("t");
await crosshair(...sda);
await key("space");
await key("shift+Left", "shift+Left");
await key("space");
await shot("keyboard-route");
await key("space");
await writes("keyboard-route", start, /\+.*track\(\[r_sda\.b\]/);
await key("Escape", "Escape");

// Lobes: the length by its key and the form of the value, then a click on the track and Enter.
await key("u");
await key("l");
await key("End", "Return");
// The dialog has the keyboard once it is drawn.
await sleep(2000);
await app.type("40mm");
await sleep(300);
await shot("tune-length");
await key("Return");
await click(...SCL);
await sleep(1000);
await shot("tune-during");
await key("Return");
await writes("tune", start, /\+tune\(.*to: 40mm/);
await key("Escape", "Escape");

// A line with a detour, which gloss then takes out.
await key("t");
await click(...sda);
for (const at of [[44, 28], [42, 28], [42, 26]]) await click(...at);
await key("Return");
const crooked = await changed(start);
check("gloss: a line to work on", /track\(\[r_sda\.b\]/.test(difference(start, crooked)));
await key("Escape", "Escape");
await key("s");
await click(43, 28);
await sleep(1000);
await shot("gloss");
await key("Return");
await writes("gloss", crooked, /\+let sda_track_1 = track\(/);
await key("Escape", "Escape");
await key("ctrl+z");
check("gloss: the line is undone as well", (await changed(text())) === start);

const spread = (samples, what) => {
  const all = samples.map((d) => d[what]).sort((a, b) => a - b);
  const at = (p) => all[Math.min(all.length - 1, Math.floor((all.length * p) / 100))];
  return `median ${at(50)} ms, p95 ${at(95)} ms, worst ${at(100)} ms`;
};
const line =
  `pointer to answer: ${spread(dragged, "answer_ms")}; to screen: ${spread(dragged, "preview_ms")} ` +
  `(${dragged.length} positions); one frame to draw: ${spread(drawn, "render_ms")} (${drawn.length} frames)`;
console.log(line);
check("the pointer waits for a preview while dragging", dragged.length > 0);
written.push(`## ${line}\n`);
writeFileSync(`${out}/w104-${app.name}-written.txt`, written.join("\n"));
await app.close();
process.exit(failed ? 1 : 0);
