// stacks.js <site> <link folder of build.py> [seconds]: checks the list of
// functions that Asyncify left alone (link.py). It runs the app with the
// names kept, records the stack of every thread at every wait while a person
// taps about, and fails when a listed function was on one of them.
const { serve, open, start, asking } = require('./browser.js'), fs = require('fs'), path = require('path');
const probe = () => {
  Error.stackTraceLimit = Infinity;
  globalThis.seen = new Map();
  // The site's frame sets `lab`; the probe joins it.
  let lab; Object.defineProperty(globalThis, 'lab', { get: () => lab, set: value => { lab = { ...value, suspending: () => { const s = new Error().stack; seen.set(s, (seen.get(s) ?? 0) + 1); } }; } });
};
(async () => {
  const [site, folder, seconds = '60'] = process.argv.slice(2);
  const server = await serve(site, { '/app/yebisu_bg.wasm': path.join(folder, 'yebisu.async.wasm') });
  const listed = new Set(fs.readFileSync(path.join(folder, 'yebisu.never-waits'), 'utf8').split('\n'));
  const { browser, page, errors } = await open();
  const { fleet } = await start(page, server.url, { which: 'new', probe });
  const until = Date.now() + seconds * 1000, tap = async (x, y, ms = 900) => { await page.touchscreen.tap(x, y); await page.waitForTimeout(ms); };
  await page.waitForTimeout(4000);
  for (const { title, want } of asking(fleet)) {
    await tap(222, 22); await page.keyboard.type(title); await page.waitForTimeout(500); await tap(200, 216, 1500);
    await tap(800, 500, 300); await page.keyboard.type(String(want)); await page.waitForTimeout(600);
    if (Date.now() > until) break;
  }
  await tap(1309, 18, 4000); await tap(269, 1010, 1500); await page.keyboard.press('Escape'); await tap(1355, 18, 800); await page.keyboard.press('Escape');
  await page.waitForTimeout(Math.max(0, until - Date.now()));
  const stacks = await page.frames().at(-1).evaluate(() => [...seen]);
  const names = new Set(), wrong = new Set(); let waits = 0;
  for (const [stack, count] of stacks) {
    waits += count;
    for (const line of stack.split('\n')) {
      const name = /at (\S+) \(?wasm:/.exec(line)?.[1]?.replace(/^.*?\bwasm\./, '');
      if (!name) continue;
      if (/5green5enter/.test(name)) break; // below it is the browser's own stack
      names.add(name); if (listed.has(name)) wrong.add(name);
    }
  }
  console.log(`${waits} waits, ${stacks.length} different stacks, ${names.size} functions on them, ${listed.size} left alone`);
  const symbols = [...names].filter(name => name.startsWith('_R')).length;
  if (symbols < 40) { console.log('FAIL only', symbols, 'Rust symbols: is this wasm file the one with names?'); process.exitCode = 1; }
  for (const name of wrong) { console.log('FAIL left alone, but it waits:', name); process.exitCode = 1; }
  if (errors.length) process.exitCode = 1;
  await browser.close(); server.close();
})().catch(error => { console.error(error); process.exit(1); });
