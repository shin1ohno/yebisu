// Shared by the tools here: a static server and a page with the app in it.
// Needs Playwright (NODE_PATH=$(npm root -g)). Nothing leaves this machine.
const http = require('http'), fs = require('fs'), path = require('path');
const TYPES = { html: 'text/html', js: 'text/javascript', wasm: 'application/wasm', jpg: 'image/jpeg', json: 'application/json' };

// The app's frame alone in the window, as the page has it.
const ALONE = '<!doctype html><style>*{margin:0;border:0}iframe{position:fixed;width:100%;height:100%}</style><iframe src="play.html"></iframe>';

// Serves `root`. `instead` maps a path to another file: a wasm file with names, for example.
function serve(root, instead = {}) {
  const server = http.createServer((request, response) => {
    const name = path.normalize(decodeURIComponent(request.url.split('?')[0])).replace(/\/$/, '/index.html');
    if (name === '/alone.html') { response.writeHead(200, { 'content-type': 'text/html' }); return response.end(ALONE); }
    const file = instead[name] ?? path.join(root, name);
    fs.readFile(file, (error, bytes) => {
      response.writeHead(error ? 404 : 200, { 'content-type': TYPES[file.split('.').pop()] ?? 'application/octet-stream', 'cache-control': 'no-store' });
      response.end(bytes);
    });
  });
  return new Promise(done => server.listen(0, '127.0.0.1', () => done({ url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() })));
}

// A browser page the size of a 13-inch iPad, with touch. `errors` collects uncaught errors.
async function open(kind = 'chromium', width = 1376, height = 1032) {
  const args = kind === 'chromium' ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] : [];
  const browser = await require('playwright')[kind].launch({ args });
  const page = await (await browser.newContext({ viewport: { width, height }, hasTouch: true })).newPage();
  const errors = [];
  page.on('pageerror', error => { errors.push(String(error)); console.log('[pageerror]', String(error.stack || error).slice(0, 800)); });
  page.on('console', message => { if (!/GL Driver|willReadFrequently|\[INFO\]/.test(message.text())) console.log(`[${message.type()}]`, message.text().slice(0, 300)); });
  return { browser, page, errors };
}

// Starts the app alone in the whole window, as the site does in its frame.
// `which` is `old`, `new` or the name of a picture of content.js with a design;
// `probe` runs in the page before the app does.
async function start(page, url, { which = 'new', job = 'ten', seed = 1, probe } = {}) {
  await page.addInitScript(() => { globalThis.told = []; addEventListener('message', e => { if (e.data?.yebisu) told.push({ at: performance.now(), ...e.data }); }); });
  if (probe) await page.addInitScript(probe);
  await page.goto(url + 'alone.html');
  return page.evaluate(async ([which, job, seed]) => {
    const [{ makeFleet }, { CONTENT }] = await Promise.all([import('/fleets.js'), import('/content.js')]);
    const get = name => fetch('/app/' + name).then(r => r.arrayBuffer());
    const files = await Promise.all(CONTENT.files.map(([name]) => get(name)));
    const { fleet, marks } = makeFleet(job, seed), shot = CONTENT.shots.find(shot => shot.src === `img/${which}.jpg`);
    const design = which === 'new' ? CONTENT.challenger.design : shot?.design ?? null;
    while (!told.some(m => m.type === 'hello')) await new Promise(done => setTimeout(done, 20));
    const began = performance.now();
    document.querySelector('iframe').contentWindow.postMessage({ yebisuStart: true, design, fleet, fonts: files.slice(1), code: files[0] }, '*');
    const at = type => Math.round(told.find(m => m.type === type).at - began);
    while (!told.some(m => m.type === 'connected')) {
      const failed = told.find(m => m.type === 'error');
      if (failed || performance.now() - began > 60000) throw Error(failed?.message ?? 'the app did not start');
      await new Promise(done => setTimeout(done, 20));
    }
    document.querySelector('iframe').focus();
    return { fleet, marks, started: at('ready'), connected: at('connected') };
  }, [which, job, seed]);
}

// The fleet's log so far, without the agents' own steps.
const log = page => page.evaluate(() => told.filter(m => m.type === 'log').flatMap(m => m.entries).filter(e => e.event !== 'phase'));

// Waits for a log entry of this kind after the first `count`; undefined when none comes.
async function next(page, event, count = 0, ms = 15000) {
  for (const until = Date.now() + ms; Date.now() < until; await page.waitForTimeout(100)) {
    const found = (await log(page)).filter(e => e.event === event)[count];
    if (found) return found;
  }
}

// Every agent that asks, as { host, agent, title, want }.
const asking = fleet => fleet.hosts.flatMap(host => host.spaces.flatMap(space => space.tabs).map((tab, index) => {
  const ask = tab[0].plan.find(step => step.do === 'ask');
  return ask && { host: host.name, agent: 't' + (index + 1), title: tab[0].title, want: ask.want };
}).filter(Boolean));

module.exports = { serve, open, start, log, next, asking };
