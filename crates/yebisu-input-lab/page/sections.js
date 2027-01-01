// The parts of the page below the bench, from data.js.
{
const $ = (id) => document.getElementById(id);
const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};
const short = new Intl.NumberFormat('ja-JP', {notation: 'compact', maximumFractionDigits: 1});

$('bench-note').textContent = DATA.timing.about;
const list = (name, lines) => {
  const made = element(name);
  made.append(...lines.map((line) => element('li', '', line)));
  return made;
};
for (const ask of DATA.asks) {
  const item = element('li');
  item.append(element('b', '', ask.title), ask.text);
  if (ask.points) item.append(list('ol', ask.points), ask.more);
  $('asks').append(item);
}
$('changes-lead').textContent = DATA.changes.lead;
$('changes-count').textContent = `変わる点の一覧(${DATA.changes.points.length} 点)`;
$('changes-points').append(...DATA.changes.points.map((point) => element('li', '', point)));

// What came of the searches behind one cell.
const CELL = {
  faults: (cell) => ['hit', `違反 ${cell.faulty}/${cell.of}`], none: () => ['', 'まだ'], closed: () => ['ok', '全部'],
  open: (cell) => ['open', `途中 ${cell.closed}/${cell.of}`],
};
for (const map of DATA.map.timings) {
  // The first map is the iPad's; another one is folded.
  const more = map !== DATA.map.timings[0];
  const part = element(more ? 'details' : 'div', 'map');
  part.append(element(more ? 'summary' : 'h4', '', map.name));
  if (more) part.append(element('p', '', map.lead));
  const table = element('table', 'grid');
  const head = element('tr');
  head.append(element('th', 'name', '開いている画面'));
  for (const family of map.families) head.append(element('th', '', family));
  table.createTHead().append(head);
  const body = table.createTBody();
  for (const row of map.rows) {
    const line = element('tr');
    line.append(element('th', 'name', DATA.surfaces[row.surface]));
    row.cells.forEach((cell, at) => {
      const [look, text] = CELL[cell.state](cell);
      const made = element('td', look);
      made.dataset.l = map.families[at];
      made.append(element('span', '', cell.state === 'none' ? '—' : short.format(cell.states)), element('b', '', text));
      line.append(made);
    });
    body.append(line);
  }
  part.append(table);
  // A family says that something in it failed or is open; this says what.
  const groups = element('ul', 'groups');
  for (const {name, places} of map.open) {
    const item = element('li');
    item.append(element('b', '', name));
    for (const place of places) {
      const [look, text] = CELL[place.state](place);
      item.append(element('span', look, `${DATA.surfaces[place.surface]} ${text}`));
    }
    groups.append(item);
  }
  if (map.open.length) part.append(element('h4', '', '途中か違反のある種類'), groups);
  if (map.whole.length) part.append(element('p', 'whole', `どの画面でも全部試した種類：${map.whole.join('、')}`));
  $('maps').append(part);
}
$('map-note').textContent = DATA.map.note;
$('map-lead').textContent = DATA.map.timings[0].lead;
$('map-kinds').textContent = `試す出来事は ${DATA.map.kinds.length} 種類です：${DATA.map.kinds.join('、')}`;

for (const [id, first] of [['real', '言語'], ['sealed', '場所']]) {
  const {lead, note, columns, rows} = DATA[id];
  $(`${id}-lead`).textContent = lead;
  $(`${id}-note`).textContent = note;
  const head = element('tr');
  for (const name of [first, '件数', ...columns.map(([, name]) => name)]) head.append(element('th', '', name));
  $(`${id}-table`).tHead.append(head);
  for (const row of rows) {
    const line = element('tr');
    line.append(element('th', 'name', row.name), element('td', '', row.all));
    for (const [key] of columns) line.append(element('td', row[key] === undefined ? 'todo' : row[key] < row.all ? 'bad' : 'good', row[key] ?? '—'));
    $(`${id}-table`).tBodies[0].append(line);
  }
}

$('fixes-lead').textContent = DATA.fixes.lead;
$('fixes-note').textContent = DATA.fixes.note;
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
const LOOKS = {now: 'いま：', '': '次：', done: ''};
for (const step of DATA.progress) $(step.state === 'done' ? 'progress-done' : 'progress').append(element('li', step.state, LOOKS[step.state] + step.text));
$('done-count').textContent = `済んだこと(${$('progress-done').children.length} 件)`;
$('stamp').textContent = DATA.stamp;
}
