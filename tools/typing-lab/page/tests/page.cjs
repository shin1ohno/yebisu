// What the checks share: a server with an artifact's rules, and the page.
"use strict";
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm" };
// What a claude.ai artifact allows, as far as the page needs it.
const POLICY = [
  "default-src 'none'", "script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'", "worker-src 'self' blob:",
  "style-src 'self' 'unsafe-inline' https://fonts.googleapis.com", "font-src https://fonts.gstatic.com data:",
  "connect-src 'self'", "img-src data: blob:",
].join("; ");

const serve = (site) => http.createServer((request, response) => {
  const name = path.join(site, path.normalize(decodeURIComponent(new URL(request.url, "http://x").pathname)));
  const target = name.endsWith("/") ? `${name}index.html` : name;
  if (!target.startsWith(site) || !fs.existsSync(target)) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, {
    "content-type": TYPES[path.extname(target)] ?? "application/octet-stream",
    "content-security-policy": POLICY,
  });
  fs.createReadStream(target).pipe(response);
});

let server = null;
const failures = [];
function expect(what, holds, detail = "") {
  console.log(`${holds ? "ok  " : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`);
  if (!holds) failures.push(what);
}

const read = (page) =>
  page.evaluate(() => {
    const { lab } = window.typingPage;
    const side = (view) => ({
      line: view.shown.caret ? view.shown.rowText(view.shown.caret.y) : "",
      text: view.shown.text(),
      unconfirmed: view.shown.unconfirmed(),
      ...view.record.numbers(),
    });
    return { old: side(lab.old), new: side(lab.new), server: lab.truths.screen.text(), idle: lab.idle };
  });

/** Nothing on its way for 300 ms. */
const settle = async (page) => {
  for (let quiet = 0; quiet < 6; ) {
    await page.waitForTimeout(50);
    quiet = (await page.evaluate(() => window.typingPage.lab.idle)) ? quiet + 1 : 0;
  }
};

/** Opens the page and waits for its prompt. `before` runs in it first. */
async function open(browser, options = {}, before = null) {
  const context = await browser.newContext({ viewport: { width: 1200, height: 800 }, ...options });
  const page = await context.newPage();
  if (before) await page.addInitScript(before);
  page.on("pageerror", (error) => failures.push(`page error: ${error.message}`) && console.log("PAGE ERROR", error.message));
  page.on("console", (message) => message.type() === "error" && console.log("console:", message.text()));
  const started = Date.now();
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  await page.waitForFunction(() => window.typingPage?.lab.truths.tty.program === "bash", null, { timeout: 60_000 });
  await settle(page);
  return { page, context, seconds: (Date.now() - started) / 1000 };
}


async function rtt(page, value) {
  await page.evaluate((value) => {
    const slider = document.getElementById("rtt");
    slider.value = value;
    slider.dispatchEvent(new Event("input"));
  }, value);
}

/** Serves `site`, runs `body` with a browser and ends with what failed. */
async function check(site, driver, body) {
  const { chromium } = require(driver);
  server = serve(path.resolve(site));
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const browser = await chromium.launch();
  try {
    await body(browser);
  } catch (error) {
    failures.push(error.message);
  } finally {
    await browser.close();
    server.close();
  }
  console.log(failures.length ? `${failures.length} failed:\n  ${failures.join("\n  ")}` : "all passed");
  process.exitCode = failures.length ? 1 : 0;
}

module.exports = { check, expect, open, read, rtt, settle };
