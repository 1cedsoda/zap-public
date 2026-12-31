// Changes from mechanical design and colliding bodies in zap-desktop on X11, on a small
// project that this script writes: the menu of an IDX and of an IDF file in the project panel and the
// proposals they make, the command in the palette, a part that stands in the lid in the 3D view, and its finding.
// Usage: DISPLAY=:N node import-board.mjs <zap binary> <zap-desktop binary> <work dir> <out dir> [en|zh]
// Needs an X server without a window manager (Xvfb), xdotool and ffmpeg. Writes w109-x11-*.png. Exit code 0 when
// every check passed. The file dialog of the system is not part of it: there is none on a bare X server.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const [zap, desktop, workDir, out] = process.argv.slice(2, 6).map((path) => resolve(path));
const lang = process.argv[6] ?? "en";
const project = join(workDir, "box");
rmSync(project, { recursive: true, force: true });
// The state of the project is kept apart, so that the proposals can be read there and nothing of the user is touched.
const state = join(workDir, "state");
rmSync(state, { recursive: true, force: true });
process.env.ZAP_STATE_DIR = state;
mkdirSync(join(project, "src"), { recursive: true });
mkdirSync(out, { recursive: true });
const write = (path, text) => writeFileSync(join(project, path), text);
write("zap.toml", '[package]\nname = "box"\n');
write(
  "src/pcb.zap",
  `use std::units::*
use std::electrical::Net
use std::mech::MountingHole
use std::package::*
use std::passive::Resistor

component Tower(package: Package = PinHeader { n: 2 }) {
  port a: Net
  port b: Net
}
board Pcb() {
  net vin
  net gnd
  let j1 = Tower() { a: vin, b: gnd }
  let j2 = Tower() { a: vin, b: gnd }
  let r1 = Resistor(value: 10kΩ ± 1%, package: Chip(I0805)) { a: vin, b: gnd }
  let screw = MountingHole()
}
`,
);
write(
  "src/main.zap",
  `use std::units::*
use std::fab::*
use std::geometry::*
use ./pcb::Pcb

module Lid() -> [body] {
  body(cuboid(from: (-19mm, -14mm, 8mm), to: (2mm, 14mm, 9mm)))
}
module Main() {
  let pcb = Pcb()
  let lid = Lid()
}

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
`,
);
const layout = `board_outline(rect(40mm, 30mm))
place(j1, at: (-10mm, 0mm))
place(j2, at: (10mm, 0mm))
place(r1, at: (0mm, 8mm))
place(screw, at: (16mm, 11mm))
`;
// What the other side sends: the board of a layout with another outline and screw.
write(
  "src/pcb.pcb.zap",
  layout.replace("rect(40mm, 30mm)", "rect(46mm, 30mm, at: (3mm, 0mm))").replace("(16mm, 11mm)", "(21mm, 11mm)"),
);
execFileSync(zap, ["export", "--idx", "mech/case.idx", "--idf", "mech/case.emn"], { cwd: project });
rmSync(join(project, "mech/case.emp"), { force: true });
write("src/pcb.pcb.zap", layout);

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const x = (...args) => execFileSync("xdotool", args.map(String)).toString().trim();
let failed = false;
function check(what, ok) {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failed = true;
}
async function key(...keys) {
  for (const k of keys) {
    x("key", k);
    await sleep(700);
  }
}
async function command(name) {
  await key("ctrl+shift+p");
  x("type", "--delay", 40, name);
  await sleep(1200);
}
const shot = (name) =>
  execFileSync("ffmpeg", [
    "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", "1400x900", "-i", process.env.DISPLAY,
    "-frames:v", "1", join(out, `w109-x11-${name}${lang === "en" ? "" : `-${lang}`}.png`),
  ]);
async function click([px, py], button = 1) {
  x("mousemove", px, py);
  x("click", button);
  await sleep(1000);
}
const proposals = () =>
  (existsSync(state) ? readdirSync(state, { recursive: true }) : [])
    .filter((path) => path.endsWith("proposals.json"))
    .flatMap((path) => JSON.parse(readFileSync(join(state, path), "utf8")));
async function proposed(count) {
  for (let i = 0; i < 40 && proposals().length < count; i++) await sleep(500);
  return proposals().length === count;
}

const app = spawn(desktop, [project, "--no-listen", "--view", "board", "--user", "hand", "--lang", lang], {
  stdio: ["ignore", "ignore", process.env.VERBOSE ? "inherit" : "ignore"],
});
process.on("exit", () => app.kill());
await sleep(Number(process.env.START_MS ?? 20000));
x("windowfocus", x("search", "--name", "ZapDesigner").split("\n")[0]);
await sleep(1000);
await shot("start");
const place = (name, fallback) => (process.env[name] ?? fallback).split(",").map(Number);
const [idf, idx] = [place("IDF_ROW", "100,94"), place("IDX_ROW", "100,116")];

await click(place("MECH_ROW", "15,72"));
await click(idx, 3);
await shot("file-menu");
await key("Down", "Return");
check("the IDX file is one proposal", await proposed(1));
await sleep(1000);
await shot("proposal");
await click(idf, 3);
await key("Down", "Return");
check("the IDF file is another", await proposed(2));
await sleep(1000);
await shot("proposal-idf");
check("nothing is written before somebody accepts", readFileSync(join(project, "src/pcb.pcb.zap"), "utf8") === layout);
check("nor is the board both sides agree on", !existsSync(join(project, "mech/board.idx")));
await command("IDF");
await shot("palette");
await key("Escape");
await key("alt+3");
await sleep(5000);
await shot("collision");
await click(place("PROBLEMS", "1325,889"));
await sleep(1000);
await shot("problems");
await click(place("FINDING", "1250,120"));
await sleep(2000);
await shot("finding");
await click(place("BOARD_TAB", "388,44"));
await sleep(2000);
await shot("finding-3d");
app.kill();
process.exit(failed ? 1 : 0);
