// posters.js <site>: takes img/old.jpg and img/new.jpg for the page from the
// app itself, ten agents waiting, at the size the page shows it.
const { serve, open, start } = require('./browser.js'), fs = require('fs'), path = require('path');
(async () => {
  const site = process.argv[2], server = await serve(site);
  fs.mkdirSync(path.join(site, 'img'), { recursive: true });
  for (const which of ['old', 'new']) {
    const { browser, page } = await open('chromium', 1274, 883);
    await start(page, server.url, { which }); await page.waitForTimeout(8000);
    await page.screenshot({ path: path.join(site, 'img', which + '.jpg'), type: 'jpeg', quality: 80 });
    await browser.close();
  }
  server.close();
})().catch(error => { console.error(error); process.exit(1); });
