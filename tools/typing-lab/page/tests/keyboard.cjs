// Checks the input side with the events that Safari on an iPad sends, as far
// as they can be made in Chromium. It does not replace a real iPad.
//   node keyboard.cjs SITE_DIR OUT_DIR [PLAYWRIGHT_MODULE]
"use strict";
const path = require("node:path");
const { check, expect, open, read, rtt, settle } = require("./page.cjs");

const [site, out, driver = "playwright"] = process.argv.slice(2);

/** Sends events to the text area; returns what the page took them for. */
const send = (page, steps) =>
  page.evaluate((steps) => {
    const { lab } = window.typingPage;
    const area = document.getElementById("keyboard");
    const taken = [];
    const press = lab.press;
    lab.press = (event) => {
      const { Key, ...text } = event;
      taken.push(Key ? { code: Key.code, modifiers: Key.modifiers } : text);
    };
    const kept = [];
    for (const [type, detail] of steps) {
      const Kind = type.startsWith("key") ? KeyboardEvent : type.startsWith("composition") ? CompositionEvent : InputEvent;
      const event = new Kind(type, { bubbles: true, cancelable: true, ...detail });
      if (detail.keyCode) Object.defineProperty(event, "keyCode", { value: detail.keyCode });
      if (detail.value !== undefined) area.value += detail.value;
      area.dispatchEvent(event);
      if (event.defaultPrevented) kept.push(type);
    }
    lab.press = press;
    return { taken, prevented: kept.length, value: area.value.length, caret: area.selectionStart };
  }, steps);

const input = (inputType, data) => ["beforeinput", { inputType, data }];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

async function events(page) {
  const is = async (what, steps, want) => {
    const { taken } = await send(page, steps);
    expect(what, same(taken, want), JSON.stringify(taken));
    await page.waitForTimeout(20);
  };
  const letter = (key, more = {}) => ["keydown", { key, ...more }];
  await is("a letter", [letter("a"), input("insertText", "a")], [{ TextCommit: "a" }]);
  await is("a smart quote becomes the pressed one", [letter('"'), input("insertText", "\u201c")], [{ TextCommit: '"' }]);
  await is("a smart apostrophe too", [letter("'"), input("insertText", "\u2019")], [{ TextCommit: "'" }]);
  await is("a curly quote typed on purpose stays", [letter("\u201c", { altKey: true, code: "BracketLeft" }), input("insertText", "\u201c")], [{ TextCommit: "\u201c" }]);
  await is("a correction comes as text", [input("insertReplacementText", "there")], [{ TextCommit: "there" }]);
  await is("Return on the software keyboard", [input("insertLineBreak", null)], [{ code: "Enter", modifiers: 0 }]);
  const held = await send(page, Array.from({ length: 5 }, () => input("deleteContentBackward", null)));
  expect("a held delete deletes each time", held.taken.length === 5 && held.taken.every(({ code }) => code === "Backspace"));
  expect("and always finds something to delete", held.prevented === 5 && held.value > 0 && held.caret === held.value, `${held.value}`);
  await is("a held delete that takes words", [input("deleteWordBackward", null)], [{ code: "Backspace", modifiers: 4 }]);
  await is("Control and a letter", [letter("c", { ctrlKey: true, code: "KeyC" })], [{ code: { Char: "c" }, modifiers: 2 }]);
  await is("Option and b", [letter("\u222b", { altKey: true, code: "KeyB" })], [{ code: { Char: "b" }, modifiers: 4 }]);
  await is("Option and Left", [letter("ArrowLeft", { altKey: true })], [{ code: "Left", modifiers: 4 }]);
  await is("Command and period", [letter(".", { metaKey: true })], [{ code: "Esc", modifiers: 0 }]);
  await is("Command and c stays with Safari", [letter("c", { metaKey: true })], []);
  // Safari: the text is written before the composition ends, and the key that
  // committed it comes last, marked as the input method's own.
  await is(
    "a Japanese commit in Safari's order",
    [
      ["keydown", { key: "k", keyCode: 229 }],
      ["compositionstart", { data: "" }],
      ["compositionupdate", { data: "か" }],
      ["beforeinput", { inputType: "insertCompositionText", data: "か", isComposing: true }],
      ["input", { inputType: "insertCompositionText", data: "か", isComposing: true, value: "か" }],
      ["compositionupdate", { data: "仮名" }],
      ["beforeinput", { inputType: "deleteCompositionText", isComposing: true }],
      ["beforeinput", { inputType: "insertFromComposition", data: "仮名", isComposing: true }],
      ["input", { inputType: "insertFromComposition", data: "仮名", isComposing: true, value: "名" }],
      ["compositionend", { data: "仮名" }],
      ["keydown", { key: "Enter", keyCode: 229 }],
    ],
    [{ TextCommit: "仮名" }],
  );
  await is(
    "a commit that an engine writes once more",
    [["compositionstart", { data: "" }], ["compositionend", { data: "亜" }], ["input", { inputType: "insertText", data: "亜", value: "亜" }]],
    [{ TextCommit: "亜" }],
  );
  await page.waitForTimeout(30);
  const after = await send(page, [input("insertText", "x")]);
  expect("the text area is as before", after.value === held.value && after.caret === held.caret, `${after.value}`);
}

/** Where the browser itself puts the caret of the text area. */
async function candidates(page, context) {
  await rtt(page, 300);
  await page.evaluate(() => document.getElementById("restart").click());
  await page.waitForTimeout(900);
  await settle(page);
  await page.click("#new .screen");
  await page.keyboard.type("echo ", { delay: 120 });
  await settle(page);
  const session = await context.newCDPSession(page);
  await session.send("Input.imeSetComposition", { text: "にほん", selectionStart: 3, selectionEnd: 3 });
  await page.waitForTimeout(100);
  const place = await page.evaluate(() => {
    const { lab, views } = window.typingPage;
    const { metrics, canvas } = views[1].renderer;
    const { caret } = lab.new.shown;
    const box = document.getElementById("keyboard").getBoundingClientRect();
    const screen = canvas.getBoundingClientRect();
    return {
      left: box.left - (screen.left + caret.x * metrics.width),
      top: box.top - (screen.top + caret.y * metrics.height),
      height: box.height - metrics.height,
      over: box.right - screen.right,
      font: getComputedStyle(document.getElementById("keyboard")).fontSize,
    };
  });
  const near = (value) => Math.abs(value) < 1;
  expect("the text area stands on the guessed caret", near(place.left) && near(place.top) && near(place.height), JSON.stringify(place));
  expect("in 16 px, so that Safari does not zoom", place.font === "16px" && place.over < 1);
  await session.send("Input.imeSetComposition", { text: "", selectionStart: 0, selectionEnd: 0 });
}

/** A software keyboard: only the visual viewport shrinks, as on iPadOS. */
const fakeViewport = () => {
  const seen = new EventTarget();
  Object.assign(seen, { height: window.innerHeight, scale: 1, offsetTop: 0 });
  Object.defineProperty(window, "visualViewport", { value: seen });
  window.raiseKeyboard = (height) => {
    seen.height = window.innerHeight - height;
    seen.dispatchEvent(new Event("resize"));
  };
  window.addEventListener("resize", () => window.raiseKeyboard(0));
};

async function software(browser) {
  // Safari's page area on an 11 inch iPad, lying and standing, and on a phone.
  for (const [width, height, keyboard] of [[1180, 745, 400], [820, 1105, 330], [390, 700, 330]]) {
    const { page, context } = await open(browser, { viewport: { width, height }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 }, fakeViewport);
    const before = await page.evaluate(() => window.typingPage.lab.rows);
    await page.tap("#new .screen");
    await page.evaluate((keyboard) => window.raiseKeyboard(keyboard), keyboard);
    await page.waitForTimeout(500);
    await page.keyboard.type("ls\n", { delay: 80 });
    await page.waitForTimeout(400);
    await settle(page);
    const { places, rows } = await page.evaluate(() => ({
      rows: window.typingPage.lab.rows,
      places: ["#old .screen", "#new .screen", "#keys"].map((name) => {
        const { top, bottom } = document.querySelector(name).getBoundingClientRect();
        return [Math.round(top), Math.round(bottom)];
      }),
    }));
    const above = height - keyboard;
    expect(`${width} x ${height}: both terminals and the keys stay above the keyboard`, places.every(([top, bottom]) => top >= 0 && bottom <= above), `${JSON.stringify(places)} of ${above}, ${rows} rows`);
    const now = await read(page);
    expect(`${width} x ${height}: both show the server's screen after the change`, now.new.text === now.server && now.old.text === now.server);
    await page.screenshot({ path: path.join(out, `software-${width}.png`), clip: { x: 0, y: 0, width, height: above } });
    await page.evaluate(() => {
      document.getElementById("keyboard").blur();
      window.raiseKeyboard(0);
    });
    await page.waitForTimeout(500);
    const back = await page.evaluate(() => window.typingPage.lab.rows);
    expect(`${width} x ${height}: the rows come back`, back === before, `${rows} then ${back}`);
    await context.close();
  }
}

check(site, driver, async (browser) => {
  const { page, context } = await open(browser);
  await page.click("#new .screen");
  await events(page);
  await candidates(page, context);
  await context.close();
  await software(browser);
});
