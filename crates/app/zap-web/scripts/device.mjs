// A device of several boards in the editor, in English and in Chinese: the mated one of the corpus and the one whose boards
// are in each other's way, from above, in 3D, with a part selected, with its findings and as a schematic.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node device.mjs <out dir> [--zap BIN] [--ui DIR]
// Writes device-*.png and device.log (what the page and the server said).
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const [outDir, ...args] = process.argv.slice(2);
const opt = (name, fallback) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : fallback);
const out = resolve(outDir);
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const ui = resolve(opt("ui", join(repo, "crates/app/zap-web/dist")));
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");
mkdirSync(out, { recursive: true });

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
async function until(what, test, ms = 120000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
    const value = await test();
    if (value) return value;
  }
  throw new Error(`timed out waiting for ${what}`);
}

/** A case of `spec/corpus/device.zap` as a project. */
function project(name) {
  const all = readFileSync(join(repo, "spec/corpus/device.zap"), "utf8");
  const [main, ...files] = all.split(`// --- case: ${name}\n`)[1].split("// --- case: ")[0].split("// --- file: ");
  const dir = join(out, `project-${name}`);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(join(dir, "src"), { recursive: true });
  writeFileSync(join(dir, "zap.toml"), `[package]\nname = "${name}"\n`);
  writeFileSync(join(dir, "src/main.zap"), main);
  for (const file of files) {
    const end = file.indexOf("\n");
    writeFileSync(join(dir, "src", file.slice(0, end).trim().replace(/^case\./, "main.")), file.slice(end + 1));
  }
  return dir;
}

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader"],
});
const log = [];
for (const [name, part] of [["ok", "main.ldo"], ["collision", "lower.tall"]]) {
  const port = await new Promise((ok) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });
  const api = `http://127.0.0.1:${port}`;
  const headers = { authorization: "Bearer device", "x-zap-agent": "reader" };
  const server = spawn(
    zap,
    ["edit", project(name), "--web", "--ui", ui, "--no-open", "--token", "device", "--listen", `127.0.0.1:${port}`],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  for (const stream of [server.stdout, server.stderr]) stream.on("data", (d) => log.push(`[${name}] [server] ${d}`));
  process.on("exit", () => server.kill("SIGINT"));
  await until("zap edit", () => fetch(`${api}/api/project`, { headers }).then((r) => r.ok, () => false));
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const [link] = await (await fetch(`${api}/api/login-links`, { method: "POST", headers })).json();
  const login = await context.newPage();
  await login.goto(link, { waitUntil: "load" });
  await login.close();
  for (const lang of ["en", "zh"]) {
    for (const [shot, query] of [
      ["3d", "view=3d"],
      ["part", `view=3d&select=${part}&panel=findings`],
      ["board", "view=board"],
      ["schematic", "view=schematic"],
    ]) {
      const page = await context.newPage();
      let frame;
      page.on("console", (m) => {
        frame ??= m.text().includes("[zap-probe] ") || undefined;
        if (!m.text().includes("[zap-probe] ")) log.push(`[${name}-${shot}-${lang}] [${m.type()}] ${m.text()}`);
      });
      page.on("pageerror", (e) => log.push(`[${name}-${shot}-${lang}] [pageerror] ${e.message}`));
      await page.goto(`${api}/?user=hand&probe=1&lang=${lang}&${query}`, { waitUntil: "load" });
      await until("a frame", () => frame);
      await sleep(6000);
      await page.screenshot({ path: join(out, `device-${name}-${shot}-${lang}.png`) });
      console.log(`device-${name}-${shot}-${lang}`);
      await page.close();
    }
  }
  await context.close();
  server.kill("SIGINT");
}
writeFileSync(join(out, "device.log"), log.join("\n") + "\n");
await browser.close();
process.exit(0);
