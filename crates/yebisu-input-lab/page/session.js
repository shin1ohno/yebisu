// The owner's session on a real iPad: steps to tick off, kept in memory only.
{
const $ = (id) => document.getElementById(id);
const {title, state, install, before, steps, open} = DATA.session;
const VERDICTS = {right: '合っている', wrong: '違う'};
const results = steps.map(() => ({verdict: null, note: ''}));
const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};

$('session-title').textContent = `${title}(${steps.length} 手順)`;
$('session-state').textContent = state;
$('session').classList.toggle('not-yet', !open);
$('session-form').disabled = !open;
$('session-install').hidden = !open;
for (const {text, command} of install) {
  const item = element('li', '', text);
  item.append(element('pre', '', command));
  $('session-install').querySelector('ol').append(item);
}
for (const line of before) $('session-before').querySelector('ul').append(element('li', '', line));

/** The result as text to paste into the chat. */
const report = () => {
  const lines = results.map(({verdict, note}, at) => {
    const said = verdict ? VERDICTS[verdict] : '未確認';
    return `${at + 1}. ${steps[at].title}：${said}${note.trim() ? ` / ${note.trim()}` : ''}`;
  });
  return [`yebisu ${title} の結果`, ...lines].join('\n');
};
const draw = () => {
  const left = steps.filter((_, at) => !results[at].verdict);
  const wrong = results.filter(({verdict}) => verdict === 'wrong').length;
  $('session-count').textContent = !left.length ? `全部確かめました。「違う」は ${wrong} 件です` : `${steps.length - left.length} / ${steps.length} 済み。残り約 ${left.reduce((sum, step) => sum + step.minutes, 0)} 分`;
  $('session-text').value = report();
};
steps.forEach((step, at) => {
  const item = element('li');
  const head = element('p', 'head');
  head.append(element('b', '', step.title), element('small', '', `${step.minutes} 分`));
  const expect = element('p', 'expect');
  expect.append(element('span', '', '正しい結果'), step.expect);
  const row = element('div', 'row');
  row.setAttribute('role', 'group');
  row.setAttribute('aria-label', `${step.title} の結果`);
  for (const [value, name] of Object.entries(VERDICTS)) {
    const button = element('button', value, name);
    button.type = 'button';
    button.setAttribute('aria-pressed', 'false');
    button.onclick = () => {
      results[at].verdict = results[at].verdict === value ? null : value;
      for (const other of row.querySelectorAll('button')) other.setAttribute('aria-pressed', other === button && !!results[at].verdict);
      draw();
    };
    row.append(button);
  }
  const note = element('input');
  note.type = 'text';
  note.placeholder = '気づいたこと(なくてもよい)';
  note.setAttribute('aria-label', `${step.title} で気づいたこと`);
  note.oninput = () => {
    results[at].note = note.value;
    draw();
  };
  row.append(note);
  item.append(head, element('p', '', step.do), expect, row);
  $('session-steps').append(item);
});
$('session-copy').onclick = async () => {
  draw();
  try {
    await navigator.clipboard.writeText(report());
    $('session-count').textContent = 'コピーしました。チャットに貼り付けてください';
    $('session-text').hidden = true;
  } catch {
    // A page inside another one may not be allowed to copy.
    $('session-text').hidden = false;
    $('session-text').select();
    $('session-count').textContent = 'コピーできませんでした。下の文章を選んでコピーしてください';
  }
};
draw();
if (!open) $('session-count').textContent = '';
}
