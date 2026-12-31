// The way into `zap edit --web` in headless Chrome: starts it on a copy of a project and checks that
//   1. a link opens the editor, joined to the session, and leaves the token in neither the address, the
//      history, the page's cookies (HttpOnly) nor its requests; the link works once;
//   2. pages of another origin connect neither without nor with the cookie (another port of the same host is
//      the same site: the browser sends the cookie, the origin check refuses);
//   3. the same server works under another host name and a path prefix behind a TLS proxy, over wss, with a
//      Secure cookie, also when the link is followed from another site.
// Usage: PW_DIR=<dir with node_modules/playwright-core> node login.mjs [--zap BIN] [--ui DIR] [--out DIR]
// Without --ui the client built into zap is used (feature `embed-web`). Needs google-chrome and openssl.
// Exit code 0 when every check passed; login-results.json and login-*.png in the output directory.
import { execFileSync, spawn } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import { createServer as createTlsServer } from "node:https";
import { createRequire } from "node:module";
import { connect } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};
const zap = resolve(opt("zap", join(repo, "target/release/zap")));
const ui = opt("ui", null);
const out = resolve(opt("out", join(repo, "crates/app/zap-web/evidence")));
const work = join(repo, "tmp/login");
const { chromium } = createRequire((process.env.PW_DIR ?? repo) + "/")("playwright-core");

const NAME = "box.example.ts.net";
const PREFIX = "/s/one";
const results = [];
function check(what, ok, detail = "") {
  results.push({ what, ok, detail });
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
}
async function waitFor(what, test, ms = 60000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const value = await test();
    if (value) return value;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`timed out waiting for ${what}`);
}
const listen = (server) => new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server.address().port)));

rmSync(work, { recursive: true, force: true });
mkdirSync(work, { recursive: true });
mkdirSync(out, { recursive: true });
const project = join(work, "divider");
cpSync(join(repo, "examples/divider"), project, { recursive: true, filter: (p) => !/\/(out|\.zap)$/.test(p) });

// The TLS proxy comes first: its port is part of the name the editor server is told to accept.
let target = 0;
const seen = [];
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", `/CN=${NAME}`,
  "-keyout", join(work, "key.pem"), "-out", join(work, "cert.pem")], { stdio: "ignore" });
const tls = { key: readFileSync(join(work, "key.pem")), cert: readFileSync(join(work, "cert.pem")) };
// As a gateway does it: strips its prefix, keeps Host, says that the browser's side is HTTPS.
const forwarded = (req) => ({ path: req.url.slice(PREFIX.length) || "/", headers: { ...req.headers, "x-forwarded-proto": "https" } });
const proxy = createTlsServer(tls, (req, res) => {
  if (!req.url.startsWith(`${PREFIX}/`)) return res.writeHead(404).end();
  const { path, headers } = forwarded(req);
  req.pipe(request({ host: "127.0.0.1", port: target, method: req.method, path, headers }, (answer) => {
    res.writeHead(answer.statusCode, answer.headers);
    answer.pipe(res);
  }));
});
proxy.on("upgrade", (req, socket, head) => {
  const { path, headers } = forwarded(req);
  seen.push(path);
  const upstream = connect(target, "127.0.0.1", () => {
    upstream.write(`GET ${path} HTTP/1.1\r\n${Object.entries(headers).map(([k, v]) => `${k}: ${v}\r\n`).join("")}\r\n`);
    upstream.write(head);
    socket.pipe(upstream).pipe(socket);
  });
  upstream.on("error", () => socket.destroy());
  socket.on("error", () => upstream.destroy());
});
const proxyPort = await listen(proxy);

const argv = ["edit", project, "--web", "--no-open", "--listen", "127.0.0.1:0", "--allow-host", `${NAME}:${proxyPort}`];
const server = spawn(zap, ui ? [...argv, "--ui", resolve(ui)] : argv, { stdio: ["ignore", "ignore", "pipe"] });
let said = "";
server.stderr.on("data", (d) => (said += d));
// Another origin: a page of another port of the same host, and by `localhost` of another site.
const other = createServer((_, res) => res.writeHead(200, { "content-type": "text/html" }).end("<title>other</title>"));
// Cookies ignore ports, so this server sees what the browser sends with a socket to the editor's host.
let carried = "";
other.on("upgrade", (req, socket) => {
  carried = req.headers.cookie ?? "";
  socket.destroy();
});
const otherPort = await listen(other);
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
  headless: true,
  args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=swiftshader",
    `--host-resolver-rules=MAP ${NAME} 127.0.0.1`],
});

/** A browser of its own, and what its pages say, request and open. */
async function visitor() {
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, ignoreHTTPSErrors: true });
  const page = await context.newPage();
  const notes = { frames: 0, requests: [], sockets: [], console: [] };
  page.on("console", (m) => (m.text().includes('[zap-probe] {"frame"') ? notes.frames++ : notes.console.push(m.text())));
  page.on("pageerror", (e) => notes.console.push(`pageerror ${e.message}`));
  page.on("request", (r) => notes.requests.push(r));
  page.on("websocket", (s) => notes.sockets.push(s.url()));
  return { context, page, notes };
}
const tokenOf = (link) => link.split("?t=")[1];

/** The checks of an opened editor. */
async function editor(what, { context, page, notes }, link, shot, secure) {
  const token = tokenOf(link);
  await waitFor(`${what}: a drawn schematic`, () => notes.frames > 0);
  await page.waitForTimeout(1500);
  await page.screenshot({ path: join(out, shot) });
  const url = page.url();
  check(`${what}: joined, the schematic is drawn`, notes.frames > 0, notes.sockets.join(" "));
  check(`${what}: no token in the address`, !url.includes(token) && !url.includes("t="), url);
  const leaks = [];
  for (const r of notes.requests.slice(1)) {
    const headers = await r.allHeaders();
    if (r.url().includes(token) || Object.values(headers).some((v) => v.includes(token))) leaks.push(r.url());
  }
  check(`${what}: no token in a later request, a socket or the console`,
    leaks.length === 0 && ![...notes.sockets, ...notes.console].some((s) => s.includes(token)), leaks.join(" "));
  const history = await (await context.newCDPSession(page)).send("Page.getNavigationHistory");
  check(`${what}: no token in the history`, !history.entries.some((e) => e.url.includes(token)),
    history.entries.map((e) => e.url).join(" "));
  const [cookie, ...more] = await context.cookies(url);
  check(`${what}: one HttpOnly SameSite=Strict session cookie`,
    more.length === 0 && cookie.httpOnly && cookie.sameSite === "Strict" && cookie.secure === secure && cookie.expires === -1
      && (await page.evaluate(() => document.cookie)) === "",
    `${cookie.name} path=${cookie.path} secure=${cookie.secure}`);
}

/** What becomes of a WebSocket that a page of another origin opens. */
const dial = (page, url) => page.evaluate((u) => new Promise((ok) => {
  const socket = new WebSocket(u);
  socket.onopen = () => ok("open");
  socket.onclose = (e) => ok(`refused ${e.code}`);
}), url);

try {
  await waitFor("zap edit", () => said.includes("agents:"));
  const [local, named] = said.match(/https?:\/\/\S+\?t=\S+/g);
  target = Number(new URL(local).port);
  const ws = `ws://127.0.0.1:${target}/session`;

  const first = await visitor();
  await first.page.goto(`${local}&view=schematic&probe=1`, { waitUntil: "load" });
  await editor("localhost", first, local, "login-localhost.png", false);
  const late = await visitor();
  const spent = await late.page.goto(local);
  check("localhost: the link works once", spent.status() === 401, (await late.page.textContent("body")).trim());
  const bare = await late.page.goto(new URL("/", local).href);
  check("localhost: no way in without a link", bare.status() === 401);

  // In the logged-in browser, so the cookie is there to be sent.
  const sameSite = await first.context.newPage();
  await sameSite.goto(`http://127.0.0.1:${otherPort}/`);
  const same = await dial(sameSite, ws);
  await dial(sameSite, `ws://127.0.0.1:${otherPort}/`);
  check("another port of the same host does not connect, though the browser sends the cookie",
    same.startsWith("refused") && carried.startsWith(`zap-${target}=`), same);
  await sameSite.goto(`http://localhost:${otherPort}/`);
  const cross = await dial(sameSite, ws);
  check("another site does not connect", cross.startsWith("refused"), cross);
  await sameSite.goto(new URL("/", local).href);
  check("the editor's own page does connect", (await dial(sameSite, ws)) === "open");

  // The link of the public name, followed from a page of another site, through the prefix of the gateway.
  const link = named.replace("/?t=", `${PREFIX}/?t=`);
  const remote = await visitor();
  await remote.page.goto(`http://localhost:${otherPort}/`);
  remote.notes.requests.length = 0;
  await remote.page.evaluate((u) => {
    const a = document.createElement("a");
    a.href = u;
    document.body.append(a);
    a.click();
  }, `${link}&view=schematic&probe=1`);
  await editor("TLS proxy", remote, link, "login-tls-proxy.png", true);
  check("TLS proxy: the socket is wss under the prefix",
    remote.notes.sockets.every((s) => s === `wss://${NAME}:${proxyPort}${PREFIX}/session`) && seen.includes("/session"),
    remote.notes.sockets.join(" "));
  await remote.page.goto(`http://localhost:${otherPort}/`);
  const foreign = await dial(remote.page, `wss://${NAME}:${proxyPort}${PREFIX}/session`);
  check("TLS proxy: another site does not connect", foreign.startsWith("refused"), foreign);
} catch (error) {
  check("run", false, `${error?.stack ?? error}\n${said}`);
}
await browser.close();
server.kill("SIGINT");
writeFileSync(join(out, "login-results.json"), JSON.stringify(results, null, 2) + "\n");
process.exit(results.every((r) => r.ok) ? 0 : 1);
