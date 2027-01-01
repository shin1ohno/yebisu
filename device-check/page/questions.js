// The owner's decisions. An answer is one document, answers/<question>, that
// only the owner may write; without the store the choices can still be read.
const $ = id => document.getElementById(id);
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter(child => child != null && child !== false));
  return node;
};

export async function showQuestions() {
  let questions;
  try {
    questions = await (await fetch("questions.json")).json();
  } catch {
    $("asked").textContent = "質問を読み込めませんでした。ページを開き直してください。";
    return;
  }
  // What still waits for an answer comes first.
  questions.sort((one, other) => Boolean(one.answer) - Boolean(other.answer));
  let answers = null; // the collection, once the store answered
  // What the owner answered elsewhere; an answer on this page replaces it.
  const told = new Map(questions.filter(({ answer }) => answer).map(({ id, answer }) => [id, answer.choice]));
  const chosen = new Map(told);
  const note = $("asked");
  const count = () => {
    note.textContent = chosen.size === questions.length ? "すべて回答済みです。変えたいときは、選び直すか、会話で教えてください。"
      : `${questions.length}問のうち${chosen.size}問に回答済みです。答えがない間は、各問の下に書いた扱いで進めます。`;
  };
  const rows = questions.map(question => {
    const buttons = question.choices_ja.map((label, index) => {
      const button = make("button", { type: "button", textContent: label, disabled: true });
      button.onclick = async () => {
        const before = chosen.get(question.id);
        for (const other of buttons) other.disabled = true;
        try {
          await answers.doc(question.id).set({ choice: index, label, at: new Date().toISOString() });
          chosen.set(question.id, index);
          status.textContent = "保存しました。";
        } catch {
          status.textContent = "保存できませんでした。もう一度選んでください。";
          if (before == null) chosen.delete(question.id);
        }
        for (const other of buttons) other.disabled = false;
        paint();
      };
      return button;
    });
    const status = make("small", { role: "status" });
    const paint = () => {
      buttons.forEach((button, index) => button.setAttribute("aria-pressed", String(chosen.get(question.id) === index)));
      count();
    };
    const row = make("li", {}, make("h3", { textContent: question.ask_ja }), make("div", { className: "picks" }, ...buttons), status,
      make("p", { textContent: question.recommend }), make("p", { className: "note", textContent: question.answer ? `回答済み（${question.answer.date}）` : `答えがない間：${question.if_unanswered}` }));
    return { id: question.id, row, buttons, paint };
  });
  $("questions").replaceChildren(...rows.map(({ row }) => row));
  rows.forEach(({ paint }) => paint());
  count();
  const db = await globalThis.claude?.use?.("db").catch(() => null);
  if (!db) {
    note.textContent = "ここでは回答を保存できません。会話で番号と答えを教えてください。";
    return;
  }
  answers = db.collection("answers");
  const late = setTimeout(() => { note.textContent = "保存先につながりません。つながるまで、回答は会話でお願いします。"; }, 10000);
  answers.onSnapshot(snapshot => {
    clearTimeout(late);
    chosen.clear();
    for (const [id, choice] of told) chosen.set(id, choice);
    for (const doc of snapshot.docs) {
      const { choice } = doc.data() ?? {};
      if (Number.isInteger(choice)) chosen.set(doc.id, choice);
    }
    for (const { buttons, paint } of rows) {
      for (const button of buttons) button.disabled = false;
      paint();
    }
  }, () => {
    clearTimeout(late);
    note.textContent = "保存先を使えません。回答は会話でお願いします。";
  });
}
