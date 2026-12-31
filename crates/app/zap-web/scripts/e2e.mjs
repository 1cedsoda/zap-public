// The browser app end to end: starts `zap edit --web --ui DIST` on a copy of a project,
// opens a login link in headless Chrome (playwright-core, WebGL2 on SwiftShader) with the probe on
// (`?probe=1`: per frame the revision, findings counts and a screen point for every pin, port, part and pad)
// and checks, on the divider:
//   1. the schematic and the board render: frames arrive with the parts' pins, and the pixels at those points
//      differ from the background;
//   2. dragging a part on the board changes exactly one line of the layout file;
//   3. an agent proposes a value through MCP (Streamable HTTP at /mcp) and a person accepts it: the browser shows the new revision
//      and the new finding.
// With `--bench INSTANCE:N` it measures edit to screen instead (or in addition): N moves of INSTANCE sent
// from the page, each after the previous one reached the screen; the summary goes into the results JSON.
//
// Usage: node e2e.mjs [--project DIR] [--zap BIN] [--dist DIR] [--out DIR] [--work DIR] [--bench inst:N]
//                     [--no-flow] [--name NAME] [--settle MS]
// Needs: a release `zap` (target/release/zap), `trunk build --release` in crates/app/zap-web (dist/),
// google-chrome, and playwright-core: PW_DIR=<dir containing node_modules/playwright-core>.
// Exit code 0 when every check passed; results in <out>/e2e-results.json, screenshots <out>/e2e-*.png.
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { readPng } from "./png.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};
const flag = (name) => args.includes(`--${name}`);
const project = resolve(opt("project", join(repo, "examples/divider")));
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const dist = resolve(opt("dist", join(repo, "crates/app/zap-web/dist")));
const out = resolve(opt("out", join(repo, "crates/app/zap-web/evidence")));
const name = opt("name", project.split("/").pop());
const work = resolve(opt("work", join(repo, "tmp/e2e", name)));
const bench = opt("bench", null);
const flow = !flag("no-flow");
const settle = Number(opt("settle", "60000"));
const require = createRequire((process.env.PW_DIR ?? repo) + "/");
const { chromium } = require("playwright-core");

const results = { project: name, checks: [], bench: null, samples: [] };
let failed = false;
function check(what, ok, detail = "") {
  results.checks.push({ what, ok, detail });
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
  if (!ok) failed = true;
  return ok;
}

// ---- processes ------------------------------------------------------------------------------------------------
const children = [];
function cleanup() {
  for (const child of children) {
    try {
      child.kill("SIGINT");
    } catch {}
  }
}
process.on("exit", cleanup);
process.on("SIGINT", () => process.exit(130));

function freePort() {
  return new Promise((ok) => {
    const s = createServer();
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });
}

async function waitFor(what, test, ms = settle, every = 100) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const value = await test();
    if (value) return value;
    await new Promise((r) => setTimeout(r, every));
  }
  throw new Error(`timed out waiting for ${what}`);
}

rmSync(work, { recursive: true, force: true });
mkdirSync(dirname(work), { recursive: true });
cpSync(project, work, { recursive: true, filter: (p) => !/\/(out|\.zap)(\/|$)/.test(p.slice(project.length)) });
mkdirSync(out, { recursive: true });

const apiPort = await freePort();
const api = `http://127.0.0.1:${apiPort}`;
const token = "e2e";
const auth = { authorization: `Bearer ${token}` };
const serve = (dir, port) => ["edit", dir, "--web", "--ui", dist, "--no-open", "--token", token, "--listen", `127.0.0.1:${port}`];
const server = spawn(zap, serve(work, apiPort), { stdio: ["ignore", "pipe", "pipe"] });
children.push(server);
let serverLog = "";
server.stdout.on("data", (d) => (serverLog += d));
server.stderr.on("data", (d) => (serverLog += d));
await waitFor("zap edit", async () => {
  try {
    return (await fetch(`${api}/api/project`, { headers: { ...auth, "x-zap-agent": "e2e" } })).ok;
  } catch {
    return false;
  }
});



// ---- the page and its probe -------------------------------------------------------------------------------------
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
children.push({ kill: () => browser.close() });
const log = [];
const frames = [];
const samples = [];
let benchLine = null;

async function open(query, port = apiPort) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  page.on("console", (m) => {
    const text = m.text();
    const at = text.indexOf("[zap-probe] ");
    if (at < 0) {
      log.push(`[${m.type()}] ${text}`);
      return;
    }
    let data;
    try {
      data = JSON.parse(text.slice(at + 12));
    } catch (error) {
      log.push(`[probe unreadable] ${error} ${text.slice(0, 300)}`);
      return;
    }
    if (data.frame) frames.push({ ...data.frame, t: Date.now() });
    if (data.sample) samples.push(data.sample);
    if (data.bench) benchLine = data.bench;
  });
  page.on("pageerror", (e) => log.push(`[pageerror] ${e.message}`));
  // Every page is a browser context of its own, so each needs a link of its own.
  const [link] = await (await fetch(`http://127.0.0.1:${port}/api/login-links`, { method: "POST", headers: auth })).json();
  await page.goto(`${link}&user=browser&probe=1&${query}`, { waitUntil: "load" });
  return page;
}

const lastFrame = (view) => frames.filter((f) => f.view === view).at(-1);
const anchor = (frame, name, kinds) => frame?.anchors.find((a) => a.name === name && (!kinds || kinds.includes(a.kind)));


// Whether something is drawn near each point: a pixel within 3 px differs from the colour at `bg`.
// Whether something is drawn near each point: a pixel within 3 px differs from the canvas background, the
// most frequent colour around the points.
async function drawnAt(page, points) {
  const png = readPng(await page.screenshot());
  const clamp = (v, hi) => Math.min(Math.max(Math.round(v), 0), hi - 1);
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  const counts = new Map();
  for (let y = clamp(Math.min(...ys) - 60, png.height); y <= clamp(Math.max(...ys) + 60, png.height); y += 2)
    for (let x = clamp(Math.min(...xs) - 60, png.width); x <= clamp(Math.max(...xs) + 60, png.width); x += 2) {
      const key = png.at(x, y).join(",");
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  const [br, bgc, bb] = [...counts.entries()].sort((a, b) => b[1] - a[1])[0][0].split(",").map(Number);
  return points.map((p) => {
    for (let dy = -3; dy <= 3; dy++)
      for (let dx = -3; dx <= 3; dx++) {
        const [r, g, b] = png.at(clamp(p.x + dx, png.width), clamp(p.y + dy, png.height));
        if (Math.abs(r - br) + Math.abs(g - bgc) + Math.abs(b - bb) > 40) return true;
      }
    return false;
  });
}

async function file(path, base = api) {
  const res = await fetch(`${base}/api/files/${path}`, { headers: { ...auth, "x-zap-agent": "e2e-reader" } });
  return (await res.json()).text;
}

// MCP over Streamable HTTP: answers come as JSON or as server-sent events.
let mcpSession = null;
let mcpId = 0;
async function mcp(method, params, notification = false) {
  const body = { jsonrpc: "2.0", method, ...(params ? { params } : {}) };
  if (!notification) body.id = ++mcpId;
  const headers = { ...auth, "content-type": "application/json", accept: "application/json, text/event-stream" };
  if (mcpSession) headers["mcp-session-id"] = mcpSession;
  const res = await fetch(`${api}/mcp`, { method: "POST", headers, body: JSON.stringify(body) });
  mcpSession = res.headers.get("mcp-session-id") ?? mcpSession;
  if (notification) return null;
  const text = await res.text();
  const json = res.headers.get("content-type")?.includes("event-stream")
    ? text.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trim()).filter(Boolean).map((l) => JSON.parse(l)).find((m) => m.id === body.id)
    : JSON.parse(text);
  if (!json || json.error) throw new Error(`mcp ${method}: ${text}`);
  return json.result;
}

const protocol = Number(
  readFileSync(join(repo, "crates/session/zap-protocol/src/lib.rs"), "utf8").match(/PROTOCOL_VERSION: u32 = (\d+)/)[1],
);
// A person on a plain WebSocket. Only the first person writes: no page may be open as the writer.
const attach = (name) => waitFor(`${name} to write (the page before it has left)`, () => attached(name), 10000);
async function attached(name) {
  const socket = new WebSocket(`ws://127.0.0.1:${apiPort}/session?token=${token}`);
  const waiting = new Map();
  let snapshot = null;
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.type === "snapshot") snapshot = message.snapshot;
    const resolve = waiting.get(message.id);
    if (resolve && ["reply", "welcome", "snapshot"].includes(message.type)) {
      waiting.delete(message.id);
      resolve(message);
    }
  };
  await new Promise((ok, fail) => ((socket.onopen = ok), (socket.onerror = fail)));
  let id = 0;
  const send = (request) =>
    new Promise((ok) => {
      waiting.set(++id, ok);
      socket.send(JSON.stringify({ id, request }));
    });
  const { info } = await send({ type: "hello", protocol, name, role: "writer" });
  if (info?.you?.role !== "writer") {
    socket.close();
    return null;
  }
  return { send, close: () => socket.close(), snapshot: () => snapshot };
}

// The server and transport alone: a plain WebSocket client that subscribes to what the page subscribes to
// (files, findings, root sheet, board) and moves `instance` n times, each after the previous reply.
async function rawBench(instance, n) {
  const { send, close, snapshot } = await attach("raw-bench");
  await send({ type: "subscribe", files: true, findings: true, views: [{ view: "schematic", sheet: "" }, { view: "board" }] });
  const board = snapshot().scenes.find((s) => s.view?.view === "board");
  const object = board?.objects.find((o) => o.path === instance);
  if (!object) throw new Error(`raw bench: ${instance} is not on the board`);
  const root = (await (await fetch(`${api}/api/project`, { headers: { ...auth, "x-zap-agent": "e2e-reader" } })).json()).root_component;
  const times = [];
  for (let i = 1; i <= n; i++) {
    const op = {
      SetPlacement: {
        instance: { segments: [root, ...instance.split(".")] },
        x_nm: object.at.x + (i % 2 ? 100000 : 0),
        y_nm: object.at.y,
        rot_udeg: object.rotation,
        side: object.bottom ? "Bottom" : "Top",
        locked: object.locked,
      },
    };
    const t0 = performance.now();
    const reply = await send({ type: "apply", ops: [op] });
    times.push(performance.now() - t0);
    if (reply.reply?.outcome !== "done") throw new Error(`raw bench: ${JSON.stringify(reply)}`);
  }
  close();
  times.sort((a, b) => a - b);
  const at = (q) => times[Math.round((times.length - 1) * q)];
  return { client: "raw-websocket", instance, moves: n, median_ms: +at(0.5).toFixed(2), p95_ms: +at(0.95).toFixed(2), max_ms: +at(1).toFixed(2) };
}

try {
  if (flow) {
    // 1. The schematic renders.
    const page = await open("view=schematic");
    // Connected pins lie under their wires: the parts and the ports are what a click reaches.
    const schNames = ["r_top", "r_bottom", "vin", "vout", "gnd"];
    const sch = await waitFor("a schematic frame with the divider's parts and ports", () => {
      const f = lastFrame("schematic");
      return f && schNames.every((n) => anchor(f, n)) ? f : null;
    });
    await page.waitForTimeout(500);
    await page.screenshot({ path: join(out, "e2e-schematic.png") });
    const schPoints = schNames.map((n) => anchor(sch, n));
    const schDrawn = await drawnAt(page, schPoints);
    check("schematic: a frame with both resistors and the three ports", true, `revision ${sch.revision}, ${sch.anchors.length} anchors`);
    check("schematic: pixels drawn at every part and port", schDrawn.every(Boolean), JSON.stringify(schDrawn));

    // 2. The board renders; a drag changes one line.
    await page.keyboard.press("Alt+2");
    const board = await waitFor("a board frame with r_top", () => {
      const f = lastFrame("board");
      return f && anchor(f, "r_top", ["instance"]) ? f : null;
    });
    await page.waitForTimeout(500);
    await page.screenshot({ path: join(out, "e2e-board.png") });
    const part = anchor(board, "r_top", ["instance"]);
    const boardDrawn = await drawnAt(page, [part, anchor(board, "r_bottom", ["instance"])]);
    check("board: pixels drawn at both parts", boardDrawn.every(Boolean), JSON.stringify(boardDrawn));
    const before = await file("src/main.pcb.zap");
    const sampleCount = samples.length;
    await page.mouse.move(part.x, part.y);
    await page.mouse.down();
    for (let i = 1; i <= 10; i++) await page.mouse.move(part.x + 8 * i, part.y + 3 * i);
    await page.mouse.up();
    await waitFor("the drag's edit-to-screen sample", () => samples.length > sampleCount);
    const drag = samples.at(-1);
    const after = await waitFor("the moved part in the layout file", async () => {
      const text = await file("src/main.pcb.zap");
      return text !== before ? text : null;
    });
    const a = before.split("\n"), b = after.split("\n");
    const changed = a.length === b.length ? a.filter((line, i) => line !== b[i]) : null;
    check(
      "drag: exactly one line of the layout file changes",
      changed !== null && changed.length === 1 && b.some((l) => l.includes("place(r_top, at:") && !a.includes(l)),
      changed ? `${changed[0]?.trim()}  ->  ${b.find((l, i) => l !== a[i])?.trim()}` : "line count changed",
    );
    check("drag: edit to screen measured", drag.what === "place (drag)", `${drag.total_ms.toFixed(1)} ms (reply after ${drag.reply_ms.toFixed(1)} ms)`);
    writeFileSync(join(out, "e2e-drag.diff"), `--- before\n${before}\n--- after\n${after}`);
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(out, "e2e-drag.png") });

    await page.close();

    // 3. An agent proposes a value through MCP, a person accepts it; the browser, now the second one, follows.
    const person = await attach("e2e-person");
    frames.length = 0;
    const watching = await open("view=board");
    const revisionBefore = (await waitFor("a board frame", () => lastFrame("board"))).revision;
    await mcp("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e-agent", version: "1" } });
    await mcp("notifications/initialized", null, true);
    const tools = (await mcp("tools/list", {})).tools.map((t) => t.name);
    check("mcp: the agent sees the tools", tools.includes("apply_operation"), tools.join(", "));
    const applied = await mcp("tools/call", {
      name: "apply_operation",
      arguments: { operations: [{ op: "set_argument", instance: "r_bottom", param: "value", value: "10kΩ ± 5%" }] },
    });
    check("mcp: apply_operation done", !applied.isError, applied.content?.[0]?.text?.slice(0, 120));
    const { proposal } = JSON.parse(applied.content?.[0]?.text ?? "{}");
    check("mcp: the agent's change waits as a proposal", proposal !== undefined && !(await file("src/main.zap")).includes("± 5%"), `proposal ${proposal}`);
    const accepted = await person.send({ type: "accept", proposal });
    check("a person accepts the proposal", accepted.reply?.outcome === "done", JSON.stringify(accepted.reply));
    const followed = await waitFor("the agent's change in the browser", () => {
      const f = lastFrame("board");
      return f && f.revision > revisionBefore && f.warnings >= 1 ? f : null;
    });
    check("browser follows the agent: new revision and the new warning", true, `revision ${revisionBefore} -> ${followed.revision}, ${followed.errors} errors, ${followed.warnings} warnings`);
    const source = await file("src/main.zap");
    check("the agent's value is in the source", source.includes("let r_bottom = Resistor(value: 10kΩ ± 5%, package: Chip(I0603))"));
    await watching.keyboard.press("Alt+1");
    await watching.waitForTimeout(1500);
    await watching.screenshot({ path: join(out, "e2e-agent.png") });
    await watching.close();
    person.close();
  }

  if (flow && name === "divider" && !flag("no-hand")) {
    // 4. By hand in the browser, from the blank design: the forms and the wire tool only, no text.
    const blank = join(dirname(work), "divider-hand");
    rmSync(blank, { recursive: true, force: true });
    mkdirSync(join(blank, "src"), { recursive: true });
    cpSync(join(project, "zap.toml"), join(blank, "zap.toml"));
    writeFileSync(join(blank, "src/main.zap"), "use std::units::*\n\nboard Main() { }\n");
    const handPort = await freePort();
    const handApi = `http://127.0.0.1:${handPort}`;
    const hand = spawn(zap, serve(blank, handPort), { stdio: "ignore" });
    children.push(hand);
    await waitFor("the hand server", async () => {
      try {
        return (await fetch(`${handApi}/api/project`, { headers: { ...auth, "x-zap-agent": "e2e-reader" } })).ok;
      } catch {
        return false;
      }
    });
    frames.length = 0;
    const page = await open("view=schematic", handPort);
    // An empty sheet may draw nothing: wait for the session instead of a frame.
    await page.waitForTimeout(8000);
    const revision = async () => (await (await fetch(`${handApi}/api/project`, { headers: { ...auth, "x-zap-agent": "e2e-reader" } })).json()).revision;
    // GPUI draws into a canvas: no DOM to query. Everything goes through the command palette and the keys,
    // which do not depend on where the toolbar puts its buttons.
    async function palette(command) {
      await page.keyboard.press("Control+Shift+P");
      await page.waitForTimeout(300);
      await page.keyboard.type(command, { delay: 10 });
      await page.waitForTimeout(200);
      await page.keyboard.press("Enter");
      await page.waitForTimeout(400);
    }
    // Opens a form from the palette, fills its fields (Tab between them), Enter submits; waits for the change.
    async function form(command, fields) {
      const before = await revision();
      await palette(command);
      await page.keyboard.press("Control+A");
      await page.keyboard.type(fields.name, { delay: 10 });
      if (fields.value) {
        await page.keyboard.press("Tab");
        await page.keyboard.type(fields.value, { delay: 10 });
      }
      await page.keyboard.press("Enter");
      await waitFor(`${command} ${fields.name}`, async () => (await revision()) > before, 20000);
    }
    // The insert dialog: search the catalog (Enter takes the best match), the value into the first parameter, the
    // package into the last (the parameters without a default stand before it), ctrl-enter puts the part in hand, a click on the sheet puts it down; then F2 renames it (it is selected).
    async function insert(part, value, casing, at, name) {
      let before = await revision();
      await palette("Insert Part");
      await page.keyboard.type(part, { delay: 10 });
      await page.waitForTimeout(300);
      await page.keyboard.press("Enter");
      await page.waitForTimeout(600);
      await page.keyboard.type(value, { delay: 10 });
      for (let i = 0; i < 5; i++) await page.keyboard.press("Tab");
      await page.keyboard.type(casing, { delay: 10 });
      if (name === "r_top") await page.screenshot({ path: join(out, "e2e-insert.png") });
      await page.keyboard.press("Control+Enter");
      await page.waitForTimeout(400);
      await page.mouse.click(...at);
      await waitFor(`${part} placed`, async () => (await revision()) > before, 20000);
      before = await revision();
      await page.waitForTimeout(400);
      await page.keyboard.press("F2");
      await page.waitForTimeout(400);
      await page.keyboard.press("Control+A");
      await page.keyboard.type(name, { delay: 10 });
      await page.keyboard.press("Enter");
      await waitFor(`renamed to ${name}`, async () => (await revision()) > before, 20000);
    }
    for (const port of ["vin", "vout", "gnd"]) await form("Add Port", { name: port });
    await insert("Resistor", "10kΩ ± 1%", "Chip(I0603)", [560, 330], "r_top");
    await insert("Resistor", "10kΩ ± 1%", "Chip(I0603)", [800, 330], "r_bottom");
    // The wire tool (alt-w: the schematic, focused, wire tool): a click on each end, no corners, at the points the probe reports.
    await page.keyboard.press("Alt+W");
    for (const [a, b] of [["vin", "r_top.a"], ["r_top.b", "vout"], ["vout", "r_bottom.a"], ["r_bottom.b", "gnd"]]) {
      const before = await revision();
      // The sheet is arranged anew after every change: fit it into the canvas (alt-0), as a person would.
      await page.keyboard.press("Alt+0");
      // The canvas between the two docks at their first widths, below the view toolbar and right of the ruler.
      const inside = (p) => p && p.x > 290 && p.x < 1115 && p.y > 115 && p.y < 850;
      const f = await waitFor(`${a} and ${b} on the schematic`, () => {
        const last = lastFrame("schematic");
        return last && last.revision === before && inside(anchor(last, a, ["pin", "port"])) && inside(anchor(last, b, ["pin", "port"])) ? last : null;
      });
      for (const end of [a, b]) {
        const p = anchor(f, end, ["pin", "port"]);
        await page.mouse.click(p.x, p.y);
        await page.waitForTimeout(200);
      }
      await waitFor(`the connection ${a} ~ ${b}`, async () => (await revision()) > before);
    }
    // Escape on the focused canvas: back to selecting.
    await page.keyboard.press("Escape");
    await form("Add Check", { name: "r_bottom.value / (r_top.value + r_bottom.value) in 0.48..0.52" });
    await page.waitForTimeout(800);
    await page.screenshot({ path: join(out, "e2e-hand.png") });
    await waitFor("the design on disk", () => readFileSync(join(blank, "src/main.zap"), "utf8").includes("assert"));
    const made = readFileSync(join(blank, "src/main.zap"), "utf8");
    const text = readFileSync(join(project, "src/main.zap"), "utf8");
    check("by hand in the browser: src/main.zap is the text version byte for byte", made === text, made === text ? "" : made);
    // The rules follow the text a moment later.
    const summary = await waitFor("the findings of the last revision", async () => {
      const answer = await (await fetch(`${handApi}/q/findings`, { headers: { ...auth, "x-zap-agent": "e2e-reader" } })).json();
      return answer.current && answer.result.items.summary;
    });
    check("by hand in the browser: no findings", summary.errors === 0 && summary.warnings === 0, JSON.stringify(summary));
    await page.close();
  }

  if (bench) {
    const [instance, count] = bench.split(":");
    const page = await open(`view=board&bench=${encodeURIComponent(bench)}`);
    await waitFor(`the bench of ${count} moves`, () => benchLine, settle * 4, 200);
    results.bench = { client: "browser", ...benchLine };
    results.samples = samples.filter((s) => s.what === "place");
    await page.close();
    results.raw = await rawBench(instance, Number(count));
    check("bench: server and transport alone", true, `median ${results.raw.median_ms} ms, p95 ${results.raw.p95_ms} ms`);
    check("bench: edit to screen measured", true, `${instance}: median ${benchLine.median_ms} ms, p95 ${benchLine.p95_ms} ms over ${benchLine.moves} moves`);  }
} catch (error) {
  check("run", false, String(error?.stack ?? error));
  let i = 0;
  for (const context of browser.contexts())
    for (const p of context.pages()) await p.screenshot({ path: join(dirname(work), `${name}-failure-${i++}.png`) }).catch(() => {});
  const last = frames.at(-1);
  console.log(`frames: ${frames.length}; last: ${JSON.stringify(last)?.slice(0, 600)}`);
}

results.frames = frames.length;
results.renderer = log.filter((l) => /WebGL|WebGPU|adapter/i.test(l)).slice(0, 3);
writeFileSync(join(out, `e2e-results${flow ? "" : `-${name}`}.json`), JSON.stringify(results, null, 2) + "\n");
writeFileSync(join(work, "..", `${name}-console.log`), log.join("\n") + "\n" + serverLog);
await browser.close();
cleanup();
process.exit(failed ? 1 : 0);
