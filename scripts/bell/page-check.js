// Serves a built page, presses its buttons and saves pictures:
// node scripts/bell/page-check.js PAGE_DIR PICTURE_DIR (needs Playwright)
const http = require("http"), fs = require("fs"), path = require("path");
const { chromium } = require("playwright");
const [dir, out] = process.argv.slice(2);
const types = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".wasm": "application/wasm", ".png": "image/png", ".webp": "image/webp", ".json": "application/json" };
(async () => {
  const server = http.createServer((q, r) => {
    const file = path.join(dir, q.url === "/" ? "index.html" : decodeURIComponent(q.url.split("?")[0]));
    fs.readFile(file, (e, d) => { if (e) { r.writeHead(404); r.end(); } else { r.writeHead(200, { "content-type": types[path.extname(file)] || "application/octet-stream" }); r.end(d); } });
  }).listen(0);
  const url = `http://127.0.0.1:${server.address().port}/`;
  const browser = await chromium.launch();
  const errors = [];
  for (const [name, width, height, scheme] of [["wide", 1280, 900, "light"], ["pane", 720, 900, "light"], ["phone", 390, 844, "dark"]]) {
    const page = await browser.newPage({ viewport: { width, height }, colorScheme: scheme });
    page.setDefaultTimeout(2500);
    page.on("pageerror", (e) => errors.push(`${name}: ${e.message}`));
    page.on("console", (m) => m.type() === "error" && !/fonts|ERR_|404/.test(m.text()) && errors.push(`${name}: ${m.text()}`));
    await page.goto(url); await page.waitForTimeout(700);
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    if (over > 0) errors.push(`${name}: ${over}px sideways`);
    await page.screenshot({ path: `${out}/${name}.png`, fullPage: true });
    if (name === "wide" && fs.existsSync(path.join(dir, "bell.wasm"))) {
      const step = async (label, f) => { try { await f(); console.log(label, "->", (await page.textContent("#verdict")).slice(0, 80)); } catch (e) { errors.push(`${label}: ${e.message.split("\n")[0]}`); } };
      const pick = (id) => page.click(`#scenarios [data-id=${id}]`);
      await step("watch allows", () => page.click("#watch [data-act]:has-text('許可')"));
      await step("replay", () => page.click("[data-act=replay]"));
      await pick("choice");
      await step("old question", () => page.click("[data-act=old]"));
      await step("phone picks 2", () => page.click("#phone [data-act]:has-text('2')"));
      await pick("bash");
      await step("swap", () => page.click("[data-act=swap]"));
      await step("stranger", () => page.click("[data-act=stranger]"));
      await step("forged level", () => page.click("[data-act=level]"));
      await pick("danger");
      await step("danger opens app", () => page.click("#phone [data-act=open]"));
      await page.locator("#try .stage").screenshot({ path: `${out}/app.png` });
      await step("app allows", () => page.click("#phone .app [data-act]:has-text('許可')"));
      await pick("edit");
      await step("reply from watch", async () => { await page.click("#watch [data-act=reply]"); await page.fill("#text-watch", "5秒ではなく10秒にしてください"); await page.click("#watch [data-act=send]"); });
      await pick("plan");
      await step("terminal first", () => page.click("[data-act=terminal]"));
      await page.click("#storm"); await page.waitForFunction(() => /ミリ秒/.test(document.querySelector("#stormout").textContent), null, { timeout: 60000 });
      console.log(await page.textContent("#stormout"));
      await page.locator("#try").screenshot({ path: `${out}/try.png` });
    }
    await page.close();
  }
  await browser.close(); server.close();
  console.log(errors.length ? "ERRORS\n" + errors.join("\n") : "no errors");
})();
