// "3D model of the part" in headless Chrome against `zap edit --web` on a small project:
//   1. the panel opens for the selected part and lists the STEP files of the project;
//   2. a file is imported by the server's CAD kernel and shown on the pads;
//   3. the command "Next Placement" turns it, and "Use this placement" writes it into the source;
//   4. the panel in Chinese, for a look.
// Usage: ZAP_OCCT=$(tools/occt.sh) PW_DIR=<dir with node_modules/playwright-core> node fit-model.mjs --ui DIR
//        [--zap BIN] [--out DIR]
// Checks the files on disk; writes w110-web-*.png. Exit code 0 when every check passed.
import { spawn } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};
const zap = resolve(opt("zap", join(repo, "target/debug/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const out = resolve(opt("out", join(repo, "crates/ui/zap-ui/evidence")));
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");
const models = join(repo, "crates/geom/zap-geom/src/cad/conformance");
const project = join(repo, "tmp/fit-model/plug");

rmSync(project, { recursive: true, force: true });
mkdirSync(join(project, "src"), { recursive: true });
mkdirSync(join(project, "models"));
mkdirSync(out, { recursive: true });
writeFileSync(join(project, "zap.toml"), '[package]\nname = "plug"\n');
writeFileSync(
  join(project, "src/main.zap"),
  `use std::units::*
use std::electrical::Net
use std::package::Package

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Header(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
board Main() {
  net x
  net y
  let j = Header() { a: x, b: y }
  let k = Header() { a: x, b: y }
}
`,
);
writeFileSync(
  join(project, "src/main.pcb.zap"),
  "place(j, at: (10mm, 10mm))\nplace(k, at: (20mm, 10mm))\nboard_outline(rect(30mm, 20mm, at: (15mm, 10mm)))\n",
);
cpSync(join(models, "header_inch.step"), join(project, "models/header.step"));
cpSync(join(models, "so8.step"), join(project, "models/so8.step"));

let failed = false;
function check(what, ok, detail = "") {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${detail}`}`);
  if (!ok) failed = true;
}
async function waitFor(what, test, ms = 60000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const value = await test();
    if (value) {
      check(what, true);
      return value;
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  check(what, false, "timed out");
  return null;
}
const sources = () =>
  readdirSync(join(project, "src"))
    .sort()
    .map((f) => `// ${f}\n${readFileSync(join(project, "src", f), "utf8")}`)
    .join("\n");

const server = spawn(zap, ["edit", project, "--web", "--no-open", "--listen", "127.0.0.1:0", "--ui", ui]);
let said = "";
for (const stream of [server.stdout, server.stderr]) stream.on("data", (d) => (said += d));
const browser = await chromium.launch({
  executablePath: "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
try {
  const link = await waitFor("the server gives a link", () => said.match(/https?:\/\/\S+\?t=\S+/)?.[0]);
  const size = { width: 1400, height: 900 };
  const context = await browser.newContext({ viewport: size });
  const login = await context.newPage();
  await login.goto(link, { waitUntil: "load" });
  await login.close();
  const page = await context.newPage();
  page.on("pageerror", (e) => check("no page error", false, e.message));
  page.on("console", (m) => m.type() === "error" && console.log(`     console: ${m.text()}`));
  const settle = (ms = 1500) => page.waitForTimeout(ms);
  const shot = (name) => page.screenshot({ path: join(out, `w110-web-${name}.png`) });
  const load = async (more) => {
    await page.goto(`${link.split("?")[0]}?user=browser&view=board&select=j${more}`, { waitUntil: "load" });
    await settle(10000);
  };
  const run = async (command) => {
    await page.keyboard.press("Control+Shift+P");
    await settle();
    await page.keyboard.type(command);
    await settle();
    await page.keyboard.press("Enter");
    await settle(3000);
  };
  // The search has the focus: the first file comes after it.
  const pick = async () => {
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await settle(15000);
  };

  await load("");
  await run("3D Model of the Part");
  await shot("files");
  await pick();
  await shot("fitting");
  await run("Next Placement");
  await shot("next");
  check("trying a model writes nothing", !sources().includes("step("));
  // "Use this placement" is the last button of the panel, which lies in the lower right corner.
  await page.mouse.click(size.width - 90, size.height - 76);
  await waitFor("the placement is in the source", () => sources().includes('step("../models/header.step")'));
  await settle(8000);
  await shot("fitted");
  console.log(sources());

  await load("&lang=zh");
  await run("器件的三维模型");
  await pick();
  await shot("fitting-zh");
} finally {
  await browser.close();
  server.kill("SIGINT");
}
process.exit(failed ? 1 : 0);
