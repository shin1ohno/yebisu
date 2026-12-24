// tour.js <site> <out prefix> [chromium|webkit] [old|new]: what a person would
// try in a minute, by touch, on the built page. Exits 1 when a step fails.
const { serve, open, start, log, next, asking } = require('./browser.js');
(async () => {
  const [site, out, kind = 'chromium', which = 'new'] = process.argv.slice(2);
  const server = await serve(site), { browser, page, errors } = await open(kind);
  const failed = [], check = (what, ok, seen = '') => { console.log(ok ? 'ok  ' : 'FAIL', what, seen); if (!ok) failed.push(what); };
  let shots = 0;
  const shot = name => page.screenshot({ path: `${out}-${shots++}-${name}.png` });
  const wait = ms => page.waitForTimeout(ms), tap = async (x, y, ms = 900) => { await page.touchscreen.tap(x, y); await wait(ms); };
  const { fleet, started, connected } = await start(page, server.url, { which });
  const began = Date.now();
  console.log(kind, which, 'window open', started, 'ms after the files arrived, 5 hosts connected', connected, 'ms');
  await wait(4000);
  await shot('start');
  if (kind === 'chromium') {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Profiler.enable'); await cdp.send('Profiler.setSamplingInterval', { interval: 500 });
    await cdp.send('Profiler.start'); await wait(5000);
    const { profile } = await cdp.send('Profiler.stop'), name = Object.fromEntries(profile.nodes.map(n => [n.id, n.callFrame.functionName]));
    let idle = 0, total = 0;
    profile.samples.forEach((sample, i) => { total += profile.timeDeltas[i]; if (/^\((idle|program)\)$/.test(name[sample])) idle += profile.timeDeltas[i]; });
    console.log('idle, 50 agents: main thread busy', (100 * (1 - idle / total)).toFixed(1) + '%');
  }

  // Search: the magnifier, a name, the first result.
  const [first, second] = asking(fleet);
  await tap(222, 22); await shot('search-open');
  await page.keyboard.type(first.title, { delay: 30 }); await wait(900); await shot('search-typed');
  const seen = (await log(page)).filter(e => e.event === 'opened').length;
  await tap(200, 216);
  const opened = await next(page, 'opened', seen); await wait(1000); await shot('search-opened');
  check('search opens the agent it names', opened?.host === first.host && opened?.agent === first.agent, JSON.stringify([first, opened]));

  // The answer, typed into the terminal.
  await tap(800, 500); await page.keyboard.type(String(first.want));
  const answered = await next(page, 'answered'); await wait(500);
  check('a typed answer reaches that agent', answered?.host === first.host && answered?.agent === first.agent && answered.right, JSON.stringify(answered));
  await shot('answered');

  if (which === 'new') {
    // The first card's own third button, "No".
    await tap(238, 252);
    check('a card\'s button answers', (await next(page, 'answered', 1))?.answer === '3');
    await wait(500); await shot('card-answered');
  }

  // Closing without a choice, then the rest of the window.
  await tap(222, 22); await tap(1000, 900); await shot('search-closed');
  await tap(1309, 18, 8000); await shot('split');
  await tap(900, 400); await page.keyboard.type('echo こんにちは'); await wait(800); await shot('typed');
  await tap(269, 1010, 1500); await shot('settings');
  await page.keyboard.press('Escape'); await wait(600);
  await page.mouse.move(150, 700); for (let i = 0; i < 60; i++) { await page.mouse.wheel(0, i < 40 ? 30 : -20); await wait(16); }
  await shot('scrolled');
  await wait(Math.max(0, 60000 - (Date.now() - began)));
  await shot('late');
  const stray = (await log(page)).filter(e => e.event === 'stray');
  check('no page errors in a minute', errors.length === 0, String(errors.length));
  console.log('stray input', JSON.stringify(stray.map(e => [e.host, e.agent, e.bytes])), '| second waiting', second?.title);
  await browser.close(); server.close();
  process.exit(failed.length ? 1 : 0);
})().catch(error => { console.error(error); process.exit(1); });
