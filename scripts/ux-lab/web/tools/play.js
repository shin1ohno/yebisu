// play.js <site> <out prefix> [chromium|webkit] [jobs] [designs]: does the
// page's tasks to their end as a person would, on its own buttons and by real
// touches, and checks the record each run leaves. The defaults are all three
// jobs (one,ten,failed) on both designs (old,new). Exits 1 when a check fails.
const { serve, open } = require('./browser.js');
// The app tells its frame how to name a control; the tool listens in to find them.
const listen = () => {
  let lab;
  Object.defineProperty(globalThis, 'lab', { get: () => lab, set: value => { lab = { ...value, controls: f => { globalThis.nameAt = f; value.controls(f); } }; } });
  addEventListener('message', e => { if (e.data?.type === 'log') (globalThis.LOG ??= []).push(...e.data.entries); });
};
(async () => {
  const [site, out, kind = 'chromium', jobs = 'one,ten,failed', designs = 'old,new'] = process.argv.slice(2);
  const server = await serve(site); let failed = 0;
  const check = (what, ok, seen = '') => { console.log(ok ? '  ok  ' : '  FAIL', what, seen); if (!ok) failed++; };
  for (const job of jobs.split(',')) for (const which of designs.split(',')) {
    const { browser, page, errors } = await open(kind), wait = ms => page.waitForTimeout(ms);
    await page.addInitScript(listen);
    await page.addInitScript(first => { try { localStorage.setItem('yebisu-first', JSON.stringify(first)); } catch {} }, which);
    await page.goto(server.url); await wait(800);
    await page.click(`#jobs button:nth-child(${{ one: 1, ten: 2, failed: 3 }[job]})`); await wait(300);
    const began = Date.now(), todo = await page.evaluate(async job => {
      const { fleet, marks } = (await import('/fleets.js')).makeFleet(job, 1), agents = {};
      for (const host of fleet.hosts) host.spaces.flatMap(space => space.tabs).forEach(([agent], i) => agents[host.name + '/t' + (i + 1)] = { title: agent.title, want: agent.plan.find(s => s.do === 'ask')?.want });
      return Object.entries(agents).filter(([id, a]) => a.want || marks.failed.some(m => m.join('/') === id)).map(([id, a]) => ({ id, ...a }));
    }, job);
    const count = todo.length;
    await page.click('.go');
    await page.waitForSelector('.cover', { state: 'detached', timeout: 90000 });
    console.log(kind, job, which, 'ready to work after', Date.now() - began, 'ms');
    const frame = page.frames().find(f => f.url().endsWith('play.html')), glass = await page.$('.glass');
    const log = async (event, id) => (await page.evaluate(() => globalThis.LOG ?? [])).filter(e => e.event === event && (!id || e.host + '/' + e.agent === id));
    const until = async (test, ms = 15000) => { for (const end = Date.now() + ms; Date.now() < end; await wait(100)) if (await test()) return true; return false; };
    // A point of the control with this name, looked for as a page of points.
    const place = (...names) => frame.evaluate(names => {
      for (let y = 6; y < innerHeight; y += 10) for (let x = 6; x < innerWidth; x += 10) if (names.includes(nameAt(x, y)) && names.includes(nameAt(x + 6, y + 6))) return [x + 6, y + 6, nameAt(x, y)];
    }, names).catch(() => undefined); // the task ended meanwhile, and its frame went
    const tap = async (x, y) => { const box = await glass.boundingBox(); await page.touchscreen.tap(box.x + x, box.y + y); };
    const press = async (name, ms = 5000) => { let at; if (!await until(async () => at = await place(name), ms)) return false; await tap(...at); return true; };
    if (job === 'one') await until(async () => (await log('phase')).some(e => e.phase === 'waiting'), 30000);
    let taps = 0, typed = 0; const tries = {};
    const card = ({ id, want }) => `attention-answer-${id.replace('/', '-')}-${want}`;
    for (let i = 0; todo.length; i++) {
      // An answer may arrive after the wait for it was over.
      for (const agent of [...todo]) if (agent.want && (await log('answered', agent.id)).length) { check('answered ' + agent.id, true, '(late)'); todo.splice(todo.indexOf(agent), 1); }
      if (!todo.length) break;
      // The new design: whichever waiting agent has its button on the screen.
      let next = todo[0], at;
      if (which === 'new' && next.want) await until(async () => at = await place(...todo.map(card)), 10000);
      if (at) {
        next = todo.find(agent => card(agent) === at[2]);
        // A card that has just moved takes no tap, so a person taps again.
        await wait(500); await tap(...at); taps++;
        if (!await until(async () => (await log('answered', next.id)).length, 6000) && (tries[next.id] = (tries[next.id] ?? 0) + 1) < 4) continue;
      }
      todo.splice(todo.indexOf(next), 1);
      const { id, title, want } = next;
      if (!at) {
        check('the magnifier opens the search', await press('sidebar-search')); taps++;
        await until(() => place('search-field'));
        if (await press('search-clear-text', 600)) taps++;
        await page.keyboard.type(title, { delay: 20 }); typed += [...title].filter(c => c.charCodeAt(0) < 128).length;
        await wait(700); const found = await press('search-result-0'); taps++;
        check('it finds ' + id, found); if (!found) await glass.screenshot({ path: `${out}-${job}-${which}-lost.png` });
        await until(() => log('shown', id).then(l => l.length)); await wait(900);
        if (want) { await tap(800, 640); taps++; await wait(400); await page.keyboard.type(String(want)); typed++; }
      }
      if (want) check('answered ' + id, await until(async () => (await log('answered', id)).length));
      if (i === 0) await glass.screenshot({ path: `${out}-${job}-${which}-a.png` });
    }
    const ended = await until(() => page.evaluate(() => (JSON.parse(localStorage.getItem('yebisu-results')) ?? []).length));
    const result = await page.evaluate(() => (JSON.parse(localStorage.getItem('yebisu-results')) ?? [])[0]);
    await wait(1500); await page.screenshot({ path: `${out}-${job}-${which}-b.png` });
    check('the task ends with a record', ended && !!result);
    if (result) {
      const { touches, ...rest } = result, of = kind => touches.filter(t => t[1] === kind);
      console.log('  record', JSON.stringify(rest)); console.log('  touches', touches.length, JSON.stringify(touches.slice(0, 14)), JSON.stringify(touches.slice(-4)));
      check('no mistakes', result.wrong === 0, String(result.wrong));
      check('every tap is recorded', of('tap').length === taps, `${of('tap').length} of ${taps}`);
      check('taps and keys add up', of('tap').length + of('key').length === result.taps, `${result.taps}, typed ${typed}`);
      check('every question and answer', job === 'failed' || (of('asked').length === count && of('answered').length === count), `${of('asked').length} asked, ${of('answered').length} answered`);
      check('taps on controls carry their names', of('tap').some(t => /^(sidebar-search|attention-answer-)/.test(t[4])));
      check('small enough to store', JSON.stringify(result).length < 200000, JSON.stringify(result).length + ' bytes');
    }
    check('no page errors', errors.length === 0, String(errors.length));
    await browser.close();
  }
  server.close();
  process.exit(failed ? 1 : 0);
})().catch(error => { console.error(error); process.exit(1); });
