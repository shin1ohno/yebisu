// The owner's answers, kept with the page so that the work can go on from them.
"use strict";
{
  const form = document.getElementById("answers"), said = document.getElementById("saved"), fields = [...form.querySelectorAll("input,select,textarea")];
  const read = () => Object.fromEntries(fields.map((one) => [one.id, one.type === "checkbox" ? one.checked : one.value]));
  let touched = false, saving = false, place = null;
  form.addEventListener("input", () => { touched = true; said.textContent = "まだ保存していません"; });
  const open = Promise.resolve(window.claude?.use("db")).then((db) => {
    place = db && db.doc("answers/owner");
    if (!place) return void (said.textContent = "ここでは保存できません。チャットで返事をください。");
    return place.get().then((snap) => {
      if (!snap.exists || touched) return;
      const kept = snap.data();
      for (const one of fields) if (one.id in kept) { if (one.type === "checkbox") one.checked = kept[one.id] === true; else one.value = String(kept[one.id]); }
      said.textContent = "保存済みの回答です";
    });
  }).catch(() => { said.textContent = "保存済みの回答を読めませんでした"; });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (saving) return;
    saving = true; said.textContent = "保存しています";
    try {
      await open;
      if (!place) throw new Error("no place");
      await place.set({ ...read(), at: Date.now() });
      touched = false; said.textContent = "保存しました。次の作業から反映します。";
    } catch { said.textContent = "保存できませんでした。チャットで返事をください。"; }
    saving = false;
  });
}

for (const button of document.querySelectorAll(".code button")) {
  button.addEventListener("click", async () => {
    const line = button.previousElementSibling;
    try {
      await navigator.clipboard.writeText(line.textContent);
      button.textContent = "コピーしました";
    } catch {
      // Where the page may not write to the clipboard, the line is marked.
      getSelection().selectAllChildren(line);
      button.textContent = "選びました";
    }
    setTimeout(() => { button.textContent = "コピー"; }, 2000);
  });
}
