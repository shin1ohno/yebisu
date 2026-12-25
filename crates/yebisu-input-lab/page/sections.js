// The parts of the page below the bench, from data.js.
{
const $ = (id) => document.getElementById(id);
const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};
const number = (count) => count.toLocaleString('ja-JP');
const short = new Intl.NumberFormat('ja-JP', {notation: 'compact', maximumFractionDigits: 1});

$('bench-note').textContent = DATA.timing.about;
for (const ask of DATA.asks) {
  const item = element('li');
  item.append(element('b', '', ask.title), ask.text);
  $('asks').append(item);
}

// What came of the searches behind one cell.
const CELL = {
  faults: (cell) => ['hit', `違反 ${number(cell.faults)}`], none: () => ['', 'まだ'], closed: () => ['ok', '全部'],
  open: (cell) => ['open', `途中 ${cell.closed}/${cell.of}`],
};
for (const map of DATA.map.timings) {
  // The first map is the iPad's; another one is folded.
  const more = map !== DATA.map.timings[0];
  const part = element(more ? 'details' : 'div', 'map');
  part.append(element(more ? 'summary' : 'h3', '', map.name), element('p', '', map.lead));
  const table = element('table', 'grid');
  const head = element('tr');
  head.append(element('th', 'name', '開いている画面'));
  for (const group of map.groups) head.append(element('th', '', group));
  table.createTHead().append(head);
  const body = table.createTBody();
  for (const row of map.rows) {
    const line = element('tr');
    line.append(element('th', 'name', DATA.surfaces[row.surface]));
    row.cells.forEach((cell, at) => {
      const [look, text] = CELL[cell.state](cell);
      const made = element('td', look);
      made.dataset.l = map.groups[at];
      made.append(element('span', '', cell.state === 'none' ? '—' : short.format(cell.states)), element('b', '', text));
      line.append(made);
    });
    body.append(line);
  }
  part.append(table);
  $('maps').append(part);
}
$('map-note').textContent = DATA.map.note;
for (const [name, count] of DATA.map.kinds) {
  const item = element('li', '', `${name} `);
  item.append(element('b', '', number(count)));
  $('kinds').append(item);
}

{
  const {lead, note, columns, rows} = DATA.sealed;
  $('sealed-lead').textContent = lead;
  $('sealed-note').textContent = note;
  const head = element('tr');
  for (const name of ['場所', '件数', ...columns.map(([, name]) => name)]) head.append(element('th', '', name));
  $('sealed-table').tHead.append(head);
  for (const row of rows) {
    const line = element('tr');
    line.append(element('th', 'name', row.name), element('td', '', row.all));
    for (const [key] of columns) line.append(element('td', row[key] === undefined ? 'todo' : row[key] < row.all ? 'bad' : 'good', row[key] ?? '—'));
    $('sealed-table').tBodies[0].append(line);
  }
}

$('fixes-lead').textContent = DATA.fixes.lead;
let filter = 'all';
const drawFixes = () => {
  const body = $('fix-table').tBodies[0];
  body.replaceChildren();
  for (const fix of DATA.fixes.list) {
    if (filter !== 'all' && fix.symptom !== filter) continue;
    const row = element('tr');
    const what = element('td', '', fix.title);
    what.append(element('code', '', ` ${fix.sha}`));
    if (fix.scenario) {
      const button = element('button', 'replay', '再生');
      button.type = 'button';
      button.setAttribute('aria-label', `${fix.id} の順番を再生`);
      button.onclick = () => window.replay({story: `${fix.id}：${fix.title}`, steps: fix.scenario, soft: fix.soft, exact: fix.exact, mac: fix.mac});
      what.append(' ', button);
    }
    row.append(element('td', '', fix.id), what, element('td', '', DATA.fixes.symptoms[fix.symptom]), element('td', fix.done ? 'good' : 'todo', fix.now));
    [...row.cells].forEach((cell, at) => { cell.dataset.l = ['番号', '直した内容', '症状', '新しいコアでは'][at]; });
    body.append(row);
  }
};
for (const [key, name] of [['all', 'すべて'], ...Object.entries(DATA.fixes.symptoms)]) {
  const count = key === 'all' ? DATA.fixes.list.length : DATA.fixes.list.filter((fix) => fix.symptom === key).length;
  const button = element('button', '', `${name} ${count}`);
  button.type = 'button';
  button.setAttribute('aria-pressed', key === filter);
  button.onclick = () => {
    filter = key;
    for (const other of $('fix-filter').children) other.setAttribute('aria-pressed', other === button);
    drawFixes();
  };
  $('fix-filter').append(button);
}
drawFixes();
for (const step of DATA.progress) $('progress').append(element('li', step.state, step.text));
$('stamp').textContent = DATA.stamp;
}
