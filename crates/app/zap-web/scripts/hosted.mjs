// A hosted session in headless Chrome, through a running gateway (`--auth none`, or with ZAP_TOKEN): the list, a new
// session, the drawn schematic, a pause under the open page, and the return at the next click.
// CHROME_RESOLVE has rules for names that no DNS knows, as `--host-resolver-rules` takes them.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node hosted.mjs <gateway> <repository> [directory] [--out DIR]
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

const args = process.argv.slice(2);
const at = args.indexOf("--out");
const out = resolve(at >= 0 ? args.splice(at, 2)[1] : "tmp/hosted");
const [gateway, repo, dir = ""] = args;
const { chromium } = createRequire(`${process.env.PW_DIR ?? process.cwd()}/`)("playwright-core");
mkdirSync(out, { recursive: true });

const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader",
    ...(process.env.CHROME_RESOLVE ? [`--host-resolver-rules=${process.env.CHROME_RESOLVE}`] : [])],
});
const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, ignoreHTTPSErrors: true });
const page = await context.newPage();
let frames = 0;
let loads = 0;
const sockets = [];
page.on("console", (m) => {
  if (m.text().includes('[zap-probe] {"frame"')) frames++;
  else console.log(`        page: ${m.text().slice(0, 200)}`);
});
page.on("load", () => loads++);
page.on("websocket", (s) => sockets.push(s.url()));
const drawn = async (what) => {
  const end = Date.now() + 90000;
  while (frames === 0) {
    if (Date.now() > end) throw new Error(`${what}: nothing drawn at ${page.url()}`);
    await page.waitForTimeout(100);
  }
  await page.waitForTimeout(2000);
  console.log(`ok      ${what}: ${page.url()} ${sockets.at(-1)}`);
};

await page.goto(gateway);
if (process.env.ZAP_TOKEN) {
  await page.fill("#token", process.env.ZAP_TOKEN);
  await page.click("button");
  await page.waitForSelector("#repo");
}
await page.fill("#repo", repo);
await page.fill("#dir", dir);
await page.click("form[action='/sessions'] button");
await page.waitForURL(/\/s\/|:\/\/[a-z2-7]{20}\./);
await page.goto(`${page.url()}?view=schematic&probe=1`);
await drawn("a new session draws its schematic");
await page.screenshot({ path: join(out, "session.png") });

// Paused from another tab, as the idle time does it.
const list = await context.newPage();
await list.goto(gateway);
await list.screenshot({ path: join(out, "list.png") });
await list.click("form[action$='/pause'] button");
await list.waitForSelector("text=paused");
await page.waitForTimeout(1000);
await page.screenshot({ path: join(out, "paused.png") });
frames = 0;
loads = 0;
await page.waitForTimeout(3000);
if (loads !== 0) throw new Error("the page came back without anybody");
await page.mouse.click(700, 450);
// The click draws the old page once more, so what is drawn counts from the new one on.
await page.waitForEvent("load", { timeout: 60000 });
frames = 0;
await drawn("a click resumes it");
await page.screenshot({ path: join(out, "resumed.png") });
await list.goto(gateway);
await list.click("form[action$='/remove'] button");
await list.waitForSelector("text=No sessions yet");
console.log("ok      removed");
await browser.close();
