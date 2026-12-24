// play.js <site> <out prefix> [one|ten|failed] [old|new] [chromium|webkit]: one
// task on the finished page, through its own buttons and real touches.
// TAPS="222,22 100,250" taps inside the app, GAP is the wait after each, ms.
const { serve, open } = require('./browser.js');
(async () => {
  const [site, out, job = 'one', which = 'new', kind = 'chromium'] = process.argv.slice(2);
  const server = await serve(site), { browser, page, errors } = await open(kind);
  await page.addInitScript(first => {
    try { localStorage.setItem('yebisu-first', JSON.stringify(first)); } catch {}
    addEventListener('message', e => { if (e.data?.type === 'log') (globalThis.LOG ??= []).push(...e.data.entries); });
  }, which);
  await page.goto(server.url); await page.waitForTimeout(800);
  console.log('page wider than the window by', await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 'px');
  await page.click(`#jobs button:nth-child(${{ one: 1, ten: 2, failed: 3 }[job]})`); await page.waitForTimeout(300);
  const began = Date.now();
  await page.click('.go');
  await page.waitForSelector('.cover', { state: 'detached', timeout: 90000 });
  console.log(kind, job, which, 'ready to work after', Date.now() - began, 'ms');
  await page.waitForTimeout(job === 'one' ? 14500 : 2500);
  const glass = await page.$('.glass');
  await glass.screenshot({ path: out + '-a.png' });
  for (const step of (process.env.TAPS ?? '').split(' ').filter(Boolean)) {
    const [x, y] = step.split(',').map(Number), box = await glass.boundingBox();
    await page.touchscreen.tap(box.x + x, box.y + y); await page.waitForTimeout(+(process.env.GAP ?? 900));
  }
  await page.waitForTimeout(1500); await page.screenshot({ path: out + '-b.png' });
  const text = selector => page.evaluate(s => document.querySelector(s).innerText.replace(/\s+/g, ' '), selector);
  console.log('log', JSON.stringify(await page.evaluate(() => (globalThis.LOG ?? []).filter(e => e.event !== 'phase').slice(-14).map(e => [e.host, e.agent, e.event, e.answer, e.right]))));
  console.log('bar', await text('.bar'), '| result', await text('#res'));
  await browser.close(); server.close();
  process.exit(errors.length ? 1 : 0);
})().catch(error => { console.error(error); process.exit(1); });
