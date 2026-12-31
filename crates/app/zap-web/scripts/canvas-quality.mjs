// The screenshot test of the canvases (docs 19, "Canvas quality"): thin lines, rulers, guides and grid, on the
// web build in headless Chrome and on the desktop build under Xvfb, at one and two device pixels per logical
// pixel. The probe reports the camera of every frame; from it follows where every tick, grid line and guide has
// to be, and the screenshot has to show it there.
//
// Usage: node canvas-quality.mjs --target web|desktop [--scale 1|2] [--webgpu] [--out DIR]
//                                [--zap BIN] [--desktop BIN] [--dist DIR]
// Web needs `zap`, `trunk build` (dist/), google-chrome and playwright-core (PW_DIR=<dir with node_modules>);
// desktop needs `zap-desktop`, Xvfb, xdotool and ffmpeg. Exit code 0 when every check passed; pictures and
// results in <out>.
import { createRequire } from "node:module";
import { spawn, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { readPng } from "./png.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : fallback);
const target = opt("target", "web");
const scale = Number(opt("scale", "1"));
const webgpu = args.includes("--webgpu");
const out = resolve(opt("out", join(repo, "tmp/canvas-quality")));
const label = `${target}${webgpu ? "-webgpu" : ""}-${scale}x`;
const project = join(repo, "tmp/canvas-quality-work", label);
const SIZE = { width: 1400, height: 900 };

mkdirSync(out, { recursive: true });
rmSync(project, { recursive: true, force: true });
cpSync(join(repo, "examples/divider"), project, {
  recursive: true,
  filter: (p) => !/\/(out|\.zap)(\/|$)/.test(p.slice(repo.length)),
});
// The project's default of the grid, which both programs have to take over: 12.7 mm lines on the sheet.
const manifest = join(project, "zap.toml");
writeFileSync(manifest, `${readFileSync(manifest, "utf8")}\n[editor.grid]\nschematic = { step = "12.7mm", snap = "2.54mm", style = "lines" }\n`);

const results = [];
function check(what, ok, detail = "") {
  results.push({ what, ok, detail });
  console.log(`${ok ? "ok  " : "FAIL"} [${label}] ${what}${detail ? `: ${detail}` : ""}`);
}
const children = [];
process.on("exit", () => children.forEach((c) => c.kill("SIGKILL")));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(what, test, ms = 90000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
    const value = await test();
    if (value) return value;
  }
  throw new Error(`timed out waiting for ${what}`);
}
const freePort = () =>
  new Promise((ok) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });

const frames = [];
function probe(text) {
  const at = text.indexOf("[zap-probe] ");
  if (at < 0) return;
  const data = JSON.parse(text.slice(at + 12));
  if (data.frame) frames.push({ ...data.frame, canvas: data.canvas, camera: data.camera });
}

// Without a GPU to share images with, Chrome leaves a WebGPU canvas out of its pictures. So the page keeps
// what it draws: after every submission the canvas's texture is copied into a buffer, the last one wins.
function keepFrames() {
  if (!navigator.gpu) return;
  let shown = null, last = null;
  const configure = GPUCanvasContext.prototype.configure;
  GPUCanvasContext.prototype.configure = function (c) {
    this.zapDevice = c.device;
    return configure.call(this, { ...c, usage: (c.usage ?? GPUTextureUsage.RENDER_ATTACHMENT) | GPUTextureUsage.COPY_SRC });
  };
  const current = GPUCanvasContext.prototype.getCurrentTexture;
  GPUCanvasContext.prototype.getCurrentTexture = function () {
    shown = { texture: current.call(this), device: this.zapDevice };
    return shown.texture;
  };
  const submit = GPUQueue.prototype.submit;
  GPUQueue.prototype.submit = function (buffers) {
    submit.call(this, buffers);
    if (!shown) return;
    const { texture, device } = shown;
    const { width, height } = texture;
    const row = Math.ceil((width * 4) / 256) * 256;
    if (last?.size !== row * height) {
      last?.buffer.destroy();
      const size = row * height;
      last = { size, row, width, height, device, buffer: device.createBuffer({ size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.COPY_SRC }) };
    }
    const encoder = device.createCommandEncoder();
    encoder.copyTextureToBuffer({ texture }, { buffer: last.buffer, bytesPerRow: row }, [width, height]);
    submit.call(this, [encoder.finish()]);
  };
  // The texture ends with the task that drew it.
  const frame = requestAnimationFrame;
  globalThis.requestAnimationFrame = (f) => frame((t) => { f(t); shown = null; });
  globalThis.lastFrame = async () => {
    const { size, row, width, height, device, buffer } = last;
    const read = device.createBuffer({ size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
    const encoder = device.createCommandEncoder();
    encoder.copyBufferToBuffer(buffer, 0, read, 0, size);
    submit.call(device.queue, [encoder.finish()]);
    await read.mapAsync(GPUMapMode.READ);
    const bytes = new Uint8Array(read.getMappedRange());
    let text = "";
    for (let y = 0; y < height; y++) text += String.fromCharCode(...bytes.subarray(y * row, y * row + width * 4));
    read.destroy();
    return { width, height, data: btoa(text) };
  };
}
// ---- the two programs, driven alike: move, down, up, wheel, key, shot --------------------------------------------
async function web() {
  const port = await freePort();
  const dist = resolve(opt("dist", join(repo, "crates/app/zap-web/dist")));
  const token = "canvas-quality";
  const headers = { authorization: `Bearer ${token}` };
  children.push(
    spawn(
      resolve(opt("zap", join(repo, "target/debug/zap"))),
      ["edit", project, "--web", "--ui", dist, "--no-open", "--token", token, "--listen", `127.0.0.1:${port}`],
      { stdio: "ignore" },
    ),
  );
  await waitFor("zap edit", () => fetch(`http://127.0.0.1:${port}/api/project`, { headers }).then((r) => r.ok, () => false));
  const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");
  const browser = await chromium.launch({
    executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
    headless: true,
    args: [
  `--force-device-scale-factor=${scale}`,
  `--window-size=${SIZE.width},${SIZE.height + 87}`,
  ...(webgpu
    ? (process.env.WEBGPU_FLAGS ?? "--enable-unsafe-webgpu --enable-features=Vulkan --use-vulkan=native --use-angle=vulkan --disable-vulkan-surface --ignore-gpu-blocklist").split(" ")
      : ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader", "--disable-features=WebGPU"]),
      ],
  });
  // The pixel ratio is the browser's own, not Playwright's emulation: an emulated one does not reach the
  // size in device pixels (`devicePixelContentBox`) the program asks the browser for.
  const context = await browser.newContext({ viewport: null });
  const page = await context.newPage();
  if (webgpu) await page.addInitScript(keepFrames);
  const log = [];
  page.on("console", (m) => (m.text().includes("[zap-probe] ") ? probe(m.text()) : log.push(m.text())));
  page.on("pageerror", (e) => log.push(`[pageerror] ${e.message}`));
  const inner = await page.evaluate(() => [innerWidth, innerHeight]);
  [SIZE.width, SIZE.height] = inner;
  const [link] = await (await fetch(`http://127.0.0.1:${port}/api/login-links`, { method: "POST", headers })).json();
  await page.goto(`${link}&user=browser&probe=1&view=schematic`);
  return {
    move: (x, y) => page.mouse.move(x, y),
    down: () => page.mouse.down(),
    up: () => page.mouse.up(),
    wheel: (dy) => page.mouse.wheel(0, dy),
    key: (key) => page.keyboard.press(key),
    type: (text) => page.keyboard.type(text, { delay: 10 }),
    shot: async (path) => {
      if (!webgpu) return void (await page.screenshot({ path }));
      const { width, height, data } = await page.evaluate(() => globalThis.lastFrame());
      spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", `${width}x${height}`, "-i", "-", "-pix_fmt", "rgb24", path], { input: Buffer.from(data, "base64") });
    },
    backing: () =>
      page.evaluate(() => {
        const c = document.querySelector("canvas");
        const r = c.getBoundingClientRect();
        return { pixels: [c.width, c.height], css: [r.width, r.height], ratio: devicePixelRatio, gpu: Boolean(navigator.gpu) };
      }),
    close: async () => {
      writeFileSync(join(out, `${label}.log`), log.join("\n"));
      await browser.close();
    },
  };
}

async function desktop() {
  const [width, height] = [SIZE.width * scale, SIZE.height * scale];
  const xvfb = spawn("Xvfb", ["-displayfd", "1", "-screen", "0", `${width}x${height}x24`], { stdio: ["ignore", "pipe", "ignore"] });
  children.push(xvfb);
  const display = `:${await new Promise((ok) => xvfb.stdout.once("data", (d) => ok(String(d).trim())))}`;
  const env = { ...process.env, DISPLAY: display, GPUI_X11_SCALE_FACTOR: String(scale) };
  const app = spawn(resolve(opt("desktop", join(repo, "target/debug/zap-desktop"))), [project, "--no-listen", "--probe", "--view", "schematic"], { env });
  children.push(app);
  let rest = "";
  app.stdout.on("data", (d) => {
    const lines = (rest + d).split("\n");
    rest = lines.pop();
    lines.forEach(probe);
  });
  const x = (...a) => {
    const r = spawnSync("xdotool", a.map(String), { env, encoding: "utf8" });
    return r.stdout.trim();
  };
  const id = await waitFor("the window", () => x("search", "--name", "ZapDesigner").split("\n")[0]);
  // Without a window manager nobody puts the window into the corner and gives it the keyboard.
    x("windowmove", id, 0, 0);
  x("windowfocus", id);
  const keys = { "Control+Shift+P": "ctrl+shift+p", Enter: "Return", Escape: "Escape" };
  return {
    move: async (px, py) => void x("mousemove", Math.round(px * scale), Math.round(py * scale)),
    down: async () => void x("mousedown", 1),
    up: async () => void x("mouseup", 1),
    wheel: async (dy) => void x("click", dy < 0 ? 4 : 5),
    key: async (key) => void x("key", keys[key]),
    type: async (text) => void x("type", "--delay", 15, text),
    shot: async (path) =>
      void spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-video_size", `${width}x${height}`, "-i", `${display}+0,0`, "-frames:v", "1", path], { env }),
    close: async () => {},
  };
}

// ---- what the picture shows ----------------------------------------------------------------------------------------
const MM = 1e6;
const differ = (a, b) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
const last = () => frames.filter((f) => f.view === "schematic").at(-1);
const anchor = (f, name) => f.anchors.find((a) => a.name === name);

// Where world coordinates lie on the screen, from the camera of a frame.
function mapping(f) {
  const [wx, wy, perDevicePixel] = f.camera;
  const nm = perDevicePixel * scale;
  const middle = [f.canvas[0] + f.canvas[2] / 2, f.canvas[1] + f.canvas[3] / 2];
  return { nm, x: (v) => middle[0] + (v - wx) / nm, y: (v) => middle[1] - (v - wy) / nm };
}

// The step between labelled ticks in millimeters, as `model/ruler.rs` picks it.
function labelled(nm) {
  const least = (64 * nm) / MM;
  for (let p = -6; ; p++) for (const m of [1, 2, 5]) if (m * 10 ** p >= least) return m * 10 ** p;
}
const multiples = (step, from, to) => {
  const all = [];
  for (let k = Math.ceil(Math.min(from, to) / step); k * step <= Math.max(from, to); k++) all.push(k * step);
  return all;
};

const app = await (target === "desktop" ? desktop() : web());
let shots = 0;
async function picture(name) {
  await sleep(700);
  const path = join(out, `${label}-${++shots}-${name}.png`);
  await app.shot(path);
  const png = readPng(readFileSync(path));
  // The colour of the device pixel that holds a logical point.
  const at = (x, y) => png.at(Math.min(Math.floor(x * scale), png.width - 1), Math.min(Math.floor(y * scale), png.height - 1));
  // Whether a mark stands at `x` (or `y` upright) within a device pixel, on `back`.
  const near = (x, y, dx, dy, back, least) => [-1, 0, 1].some((d) => differ(at(x + (d * dx) / scale, y + (d * dy) / scale), back) >= least);
  return { ...png, px: at, near };
}
async function palette(command) {
  await app.key("Control+Shift+P");
  await sleep(500);
  await app.type(command);
  await sleep(400);
  await app.key("Enter");
  await sleep(600);
}

try {
  await waitFor("a frame of the schematic", () => last() && anchor(last(), "vin") && anchor(last(), "gnd"));
  await sleep(1500);
  await app.move(700, 890);
  let f = last();
  let [cx, cy, cw, ch] = f.canvas;
  let map = mapping(f);
  let p = await picture("start");
  check("the picture has every device pixel", p.width === SIZE.width * scale, `${p.width} x ${p.height}`);
  if (app.backing) {
    const b = await app.backing();
    const fits = b.pixels.every((v, i) => Math.abs(v - b.css[i] * b.ratio) < 1);
    check("the browser canvas is as large as its device pixels", fits && b.ratio === scale, JSON.stringify(b));
  }

  // Rulers: a tick at every labelled value, none right beside it, on both edges.
  const ticks = (p, map) => {
    const step = labelled(map.nm) * MM;
    const top = p.px(cx + 1, cy - 20), left = p.px(cx - 40, cy + 1);
    const xs = multiples(step, (cx - map.x(0)) * map.nm, (cx + cw - map.x(0)) * map.nm).map(map.x).filter((x) => x > cx + 8 && x < cx + cw - 8);
    const ys = multiples(step, (map.y(0) - cy) * map.nm, (map.y(0) - cy - ch) * map.nm).map(map.y).filter((y) => y > cy + 8 && y < cy + ch - 8);
    const ruleY = cy - 6, ruleX = cx - 6;
    return {
      step,
      xs: xs.map((x) => p.near(x, ruleY, 1, 0, top, 25) && !p.near(x + 5, ruleY, 1, 0, top, 25)),
      ys: ys.map((y) => p.near(ruleX, y, 0, 1, left, 25) && !p.near(ruleX, y + 5, 0, 1, left, 25)),
    };
  };
  let t = ticks(p, map);
  check("rulers: ticks at every labelled value", t.xs.length >= 5 && t.ys.length >= 5 && [...t.xs, ...t.ys].every(Boolean), `every ${t.step / MM} mm, ${t.xs.length} across, ${t.ys.length} down`);

  // The project's grid: lines every 12.7 mm, on whole device pixels, and nothing halfway between them.
  const back = (p, x, y) => p.px(x, y);
  const lines = (p, map, step) => {
    // Along a row and a column in empty parts of the sheet.
    const row = map.y(5 * MM), column = map.x(17 * MM);
    const xs = multiples(step, 14 * MM, 55 * MM).map(map.x);
    const ys = multiples(step, -8 * MM, 14 * MM).map(map.y);
    const half = (step / map.nm) * 0.37;
    return [
      ...xs.map((x) => p.near(x, row, 1, 0, back(p, x + half, row), 12)),
      ...ys.map((y) => p.near(column, y, 0, 1, back(p, column, y + half), 12)),
      xs.every((x) => differ(p.px(x + half, row), p.px(x + half + 3, row)) < 12),
    ];
  };
  let g = lines(p, map, 12.7 * MM);
  check("grid: the project's lines every 12.7 mm", g.length >= 5 && g.every(Boolean), JSON.stringify(g));

  // Smooth strokes: along the slanted lines of the resistor every step of coverage occurs.
  const shades = (p, map) => {
    const seen = { back: 0, full: 0, between: 0 };
    const ground = p.px(map.x(30 * MM), map.y(5 * MM));
    let strongest = 0;
    const values = [];
    // `r_bottom` lies at (20 mm, 20 mm) in `src/main.sch.zap`.
    for (let y = map.y(22.2 * MM); y < map.y(18.4 * MM); y += 1 / scale)
      for (let x = map.x(6.6 * MM); x < map.x(16.4 * MM); x += 1 / scale) {
        const d = differ(p.px(x, y), ground);
        values.push(d);
        strongest = Math.max(strongest, d);
      }
    for (const d of values) seen[d < 0.12 * strongest ? "back" : d > 0.88 * strongest ? "full" : "between"]++;
    const kinds = new Set(values.filter((d) => d > 0.12 * strongest && d < 0.88 * strongest).map((d) => Math.round((8 * d) / strongest)));
    return { ...seen, kinds: kinds.size, strongest };
  };
  const s = shades(p, map);
  check("lines: slanted strokes have smooth edges", s.strongest > 200 && s.between > 0.1 * s.full && s.kinds >= 5, JSON.stringify(s));

  // The pointer on both rulers.
  const [mx, my] = [map.x(26 * MM), map.y(6 * MM)];
  const before = [p.px(mx, cy - 20), p.px(cx - 40, my)];
  await app.move(mx, my);
  p = await picture("pointer");
  check("rulers: the pointer is marked", p.near(mx, cy - 20, 1, 0, before[0], 60) && p.near(cx - 40, my, 0, 1, before[1], 60));

  // The selection's extent.
  const part = anchor(f, "r_top");
  await app.move(part.x, part.y);
  await app.down();
  await app.up();
  await app.move(700, 890);
  p = await picture("selection");
  const plain = p.px(cx + 1, cy - 21);
  const over = [22, 26, 33].map((v) => differ(p.px(map.x(v * MM), cy - 21), plain));
  const beside = [2, 47].map((v) => differ(p.px(map.x(v * MM), cy - 21), plain));
  check("rulers: the selection's extent is highlighted", over.every((d) => d > 30) && beside.every((d) => d < 10), `${over} beside ${beside}`);
  const nowhere = [map.x(17 * MM), map.y(5 * MM)];
  await app.move(...nowhere);
  await app.down();
  await app.up();

  // A guide out of the left ruler, on the snap step (2.54 mm of the project): 20.32 mm.
  const guideX = map.x(20.32 * MM), empty = map.y(5 * MM);
  await app.move(cx - 20, cy + 300);
  await app.down();
  for (const v of [5, 15, 20.8]) await app.move(map.x(v * MM), cy + 300);
  await app.up();
  await app.move(700, 890);
  p = await picture("guide");
  const dashes = Array.from({ length: 40 }, (_, i) => p.near(guideX, empty + i, 1, 0, p.px(guideX + 6, empty + i), 60));
  check("guide: dragged from the ruler, snapped, dashed", dashes.filter(Boolean).length >= 20 && dashes.some((d) => !d), `${dashes.filter(Boolean).length} of 40 pixels`);

  // Dots in place of lines, from the command palette.
  await palette("Remove All Guides");
  await palette("Grid as Dots");
  await app.move(700, 890);
  p = await picture("dots");
  check("guide: removed by the command", !p.near(guideX, empty, 1, 0, p.px(guideX + 6, empty), 60) && !p.near(guideX, empty + 6, 1, 0, p.px(guideX + 6, empty + 6), 60));
  const dot = [25.4, 38.1].map((v) => p.near(map.x(v * MM), map.y(0), 1, 0, p.px(map.x(v * MM) + 6, map.y(0) + 6), 12));
  const gone = differ(p.px(map.x(25.4 * MM), map.y(5 * MM)), p.px(map.x(25.4 * MM) + 6, map.y(5 * MM))) < 12;
  check("grid: dots at the crossings only", dot.every(Boolean) && gone, JSON.stringify([...dot, gone]));

  // Far out: the lines are thinner than a pixel and still unbroken and even, the rulers follow.
  await app.move(cx + cw / 2, cy + ch / 2);
  const start = frames.length;
  while (map.nm < 0.55 * MM) {
    const n = frames.length;
    await app.wheel(60);
    await waitFor("the zoomed frame", () => frames.length > n, 20000);
    await sleep(250);
    map = mapping(last());
  }
  await app.move(700, 890);
  f = last();
  p = await picture("far-out");
  t = ticks(p, map);
  check("rulers: ticks follow the zoom", [...t.xs, ...t.ys].every(Boolean), `every ${t.step / MM} mm after ${frames.length - start} steps`);
  // The wire from the port `vin`, column by column, between a dot of the grid (38.1 mm) and its bend.
  const row = map.y(40.64 * MM);
  const strength = [];
  for (let x = map.x(39.5 * MM); x < map.x(45.5 * MM); x += 1 / scale) {
    const sum = [-2, -1, 0, 1, 2].reduce((a, d) => a + differ(p.px(x, row + d / scale), p.px(x, row - 6)), 0);
    strength.push(sum);
  }
  const [low, high] = [Math.min(...strength), Math.max(...strength)];
  check("lines: a hairline is unbroken and even", strength.length >= 8 && low > 60 && low > 0.85 * high, `${strength.length} columns, ${low} to ${high}, ${(map.nm / MM).toFixed(2)} mm a pixel`);
} catch (error) {
  check("the run", false, String(error.stack ?? error));
}
writeFileSync(join(out, `${label}.json`), JSON.stringify(results, null, 2));
await app.close();
process.exit(results.every((r) => r.ok) ? 0 : 1);
