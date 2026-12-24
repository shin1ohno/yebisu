// Checks the assembled page in Chromium: types into both views and reads what
// they show and when.   node check.cjs SITE_DIR OUT_DIR [PLAYWRIGHT_MODULE [typing]]
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { check, expect, open, read, rtt, settle } = require("./page.cjs");

const [site, out, driver = "playwright", only = ""] = process.argv.slice(2);

/** The wrong guesses themselves: what was drawn, and the server's screens. */
const misses = (page) =>
  page.evaluate(() =>
    window.typingPage.lab.new.record.misses.slice(0, 5).map(({ key, shown, contained, screens }) => ({
      key: key.number,
      event: key.event,
      contained,
      line: shown.rowText(shown.caret.y),
      caret: shown.caret,
      guess: Array.from({ length: shown.overlay.length / 6 }, (_, at) => {
        const [x, y, symbol] = shown.overlay.subarray(at * 6, at * 6 + 3);
        return `${x},${y} ${String.fromCodePoint(symbol)}`;
      }).join(" | "),
      server: screens.map((screen) => `${screen.caret?.x},${screen.caret?.y} ${screen.rowText(screen.caret?.y ?? 0)}`),
    })),
  );

/** Presses one key and reads both views in the picture right after it. */
async function press(page, name) {
  await page.keyboard.press(name);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  return read(page);
}

async function typing(page, delay) {
  await rtt(page, delay);
  await page.click("#restart");
  await page.waitForTimeout(700 + delay);
  await settle(page);
  // The first letters prove the echo; the rest must show at once.
  await page.keyboard.type("echo ", { delay: 120 });
  await page.waitForTimeout(delay + 200);
  let seen = 0;
  let early = 0;
  let line = "echo ";
  for (const letter of "hello there") {
    line += letter;
    const now = await press(page, letter === " " ? "Space" : letter);
    if (now.new.line.endsWith(line.trimEnd())) seen++;
    if (now.old.line.endsWith(line.trimEnd()) && letter !== " ") early++;
    await page.waitForTimeout(90);
  }
  await settle(page);
  const end = await read(page);
  expect(`${delay} ms: the new view shows each letter in the next picture`, seen === 11, `${seen} of 11`);
  expect(`${delay} ms: the old view does not`, early === 0, `${early} early`);
  expect(`${delay} ms: both end as the server`, end.new.text === end.server && end.old.text === end.server);
  expect(`${delay} ms: no wrong character`, end.new.wrong === 0, JSON.stringify(await misses(page)));
  const number = (side) => `p50 ${side.p50?.toFixed(1)} p95 ${side.p95?.toFixed(1)} without the display's wait ${side.ready95?.toFixed(1)} (${side.keys} keys)`;
  console.log(`     old ${number(end.old)}\n     new ${number(end.new)}`);
}

async function vim(page, delay) {
  await rtt(page, delay);
  await page.click("#restart");
  await page.waitForTimeout(700 + delay);
  await settle(page);
  await page.keyboard.type("vim memo.txt\n", { delay: 60 });
  await page.waitForFunction(() => window.typingPage.lab.new.shown.text().includes("コーヒー豆"), null, { timeout: 20_000 });
  await settle(page);
  await page.keyboard.press("i");
  await page.waitForTimeout(delay + 300);
  await settle(page);
  await page.evaluate(() => window.typingPage.lab.clearNumbers());
  await page.keyboard.type("buy milk today", { delay: 110 });
  await settle(page);
  const end = await read(page);
  expect(`vim ${delay} ms: both end as the server`, end.new.text === end.server && end.old.text === end.server);
  expect(`vim ${delay} ms: the text is in`, end.server.includes("buy milk today買い物メモ"));
  expect(`vim ${delay} ms: no wrong character`, end.new.wrong === 0, JSON.stringify(await misses(page)));
  console.log(`     old p50 ${end.old.p50?.toFixed(1)}  new p50 ${end.new.p50?.toFixed(1)} p95 ${end.new.p95?.toFixed(1)} (${end.new.keys} keys)`);
  await page.screenshot({ path: path.join(out, `vim-${delay}.png`) });
  await page.keyboard.press("Escape");
  await page.keyboard.type(":q!\n", { delay: 80 });
  await page.waitForTimeout(delay + 500);
}

async function password(page) {
  await rtt(page, 200);
  await page.click("#restart");
  await page.waitForTimeout(900);
  await settle(page);
  await page.keyboard.type("read -s\n", { delay: 90 });
  await settle(page);
  const before = await read(page);
  let shown = 0;
  for (const letter of "secret") {
    const now = await press(page, letter);
    if (now.new.text !== before.server || now.new.unconfirmed > 0) shown++;
  }
  await settle(page);
  const end = await read(page);
  expect("read -s: nothing is drawn", shown === 0 && end.new.leaked === 0 && end.server === before.server, `${shown}`);
  await page.keyboard.press("Enter");
  await settle(page);
}

/** A Japanese commit through the browser's own composition events. */
async function japanese(page, context) {
  await rtt(page, 300);
  await page.click("#restart");
  await page.waitForTimeout(1000);
  await settle(page);
  await page.keyboard.type("echo ", { delay: 100 });
  await settle(page);
  const session = await context.newCDPSession(page);
  for (const marked of ["に", "にほ", "にほん", "日本"]) {
    await session.send("Input.imeSetComposition", { text: marked, selectionStart: marked.length, selectionEnd: marked.length });
    await page.waitForTimeout(60);
  }
  await page.screenshot({ path: path.join(out, "marked.png") });
  const keys = await page.evaluate(() => window.typingPage.lab.pressed);
  await session.send("Input.insertText", { text: "日本" });
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const now = await read(page);
  const after = await page.evaluate(() => window.typingPage.lab.pressed);
  expect("a Japanese commit is one event", after === keys + 1, `${after - keys}`);
  expect("a Japanese commit shows at once", now.new.line.endsWith("echo 日本") && !now.old.line.endsWith("日本"), now.new.line);
  await settle(page);
  const end = await read(page);
  expect("a Japanese commit ends as the server", end.new.text === end.server && end.old.text === end.server && end.server.includes("echo 日本"));
}

async function stall(page) {
  await page.click("#stall");
  await page.keyboard.type("abcdef", { delay: 100 });
  await page.waitForTimeout(700);
  const sign = await page.textContent("#unconfirmed");
  expect("a stall says what is unconfirmed", /未確定 \d+文字・[\d.]+秒前から/.test(sign), sign);
  await page.screenshot({ path: path.join(out, "stall.png") });
  await settle(page);
  const end = await read(page);
  expect("after the stall both are the server's", end.new.text === end.server && end.old.text === end.server);
}

async function looks(browser) {
  for (const [width, height] of [[1200, 800], [1180, 820], [700, 900], [400, 800]]) {
    for (const scheme of ["light", "dark"]) {
      const { page, context } = await open(browser, { viewport: { width, height }, colorScheme: scheme, deviceScaleFactor: 2, hasTouch: width !== 1200, isMobile: width !== 1200 });
      await page.click("#new .screen");
      await page.keyboard.type("ls -l\n", { delay: 60 });
      await page.waitForTimeout(500);
      await page.keyboard.type("echo hel", { delay: 40 });
      await page.waitForTimeout(40);
      const sideways = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      expect(`${width} px ${scheme}: no sideways scroll`, sideways <= 0, `${sideways}`);
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.screenshot({ path: path.join(out, `look-${width}-${scheme}.png`) });
      if (scheme === "light" || width === 400) await page.screenshot({ path: path.join(out, `full-${width}-${scheme}.png`), fullPage: true });
      await context.close();
    }
  }
}

fs.mkdirSync(out, { recursive: true });
check(site, driver, async (browser) => {
  const { page, context, seconds } = await open(browser);
  console.log(`     prompt after ${seconds.toFixed(1)} s`);
  for (const delay of [50, 400]) await typing(page, delay);
  for (const delay of [50, 400]) await vim(page, delay);
  await password(page);
  await japanese(page, context);
  await stall(page);
  await context.close();
  if (only !== "typing") await looks(browser);
});
