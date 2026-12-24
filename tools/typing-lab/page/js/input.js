// Turns what the keyboard, an input method or the on-screen keys do into the
// app's own input events. One Japanese commit is one text event.
//
// The text area always holds one invisible character: iPadOS repeats a held
// delete key only while there is something to delete.

const SENTINEL = "\u200b";
const SHIFT = 1;
const CONTROL = 2;
const ALT = 4;

const NAMED = {
  ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", ArrowUp: "Up",
  Backspace: "Backspace", Delete: "Delete", End: "End", Enter: "Enter", Escape: "Esc",
  Home: "Home", Insert: "Insert", PageDown: "PageDown", PageUp: "PageUp", Tab: "Tab",
};

export const text = (value) => ({ TextCommit: value });

export const key = (code, modifiers = 0, repeat = false) => ({
  Key: {
    code: code === "Tab" && modifiers & SHIFT ? "BackTab" : code,
    modifiers,
    kind: repeat ? "Repeat" : "Press",
    repeat_count: 1,
    shifted_codepoint: null,
    generated_text: null,
    tracks_release: false,
    physical_key_id: null,
    windows_record: null,
  },
});

export class Keyboard {
  /**
   * `on.event(event, stamp)` takes each input event with the moment its key
   * went down; `on.marked(text)` the text not committed yet.
   */
  constructor(area, on) {
    this.area = area;
    this.on = on;
    this.composing = false;
    this.controlNext = false;
    this.stamp = 0;
    this.#rest();
    const listen = (name, handler) => area.addEventListener(name, (event) => handler.call(this, event));
    listen("keydown", this.#keydown);
    listen("beforeinput", this.#beforeInput);
    listen("input", this.#input);
    listen("compositionstart", this.#compositionStart);
    listen("compositionupdate", this.#compositionUpdate);
    listen("compositionend", this.#compositionEnd);
    listen("paste", this.#paste);
    listen("blur", () => this.composing && this.#compositionEnd({ data: "" }));
  }

  /** The next letter is typed with Control (the on-screen key). */
  setControl(on) {
    this.controlNext = on;
    this.on.control?.(on);
  }

  /** An on-screen key. */
  tap(code, stamp) {
    const modifiers = this.controlNext ? CONTROL : 0;
    this.setControl(false);
    this.on.event(key(code, modifiers), stamp);
  }

  #rest() {
    this.area.value = SENTINEL;
    this.area.setSelectionRange(1, 1);
  }

  /** The moment the key went down, when the browser gives a sane one. */
  #at(event) {
    const now = performance.now();
    const stamp = event.timeStamp;
    return stamp > 0 && stamp <= now && now - stamp < 1000 ? stamp : now;
  }

  #keydown(event) {
    this.stamp = this.#at(event);
    // Keys the input method handles itself: its text comes as a commit.
    if (event.isComposing || this.composing || event.keyCode === 229) return;
    if (event.metaKey) return;
    const modifiers =
      (event.shiftKey ? SHIFT : 0) | (event.ctrlKey || this.controlNext ? CONTROL : 0) | (event.altKey ? ALT : 0);
    const named = NAMED[event.key];
    if (named) {
      event.preventDefault();
      this.setControl(false);
      this.on.event(key(named, modifiers, event.repeat), this.stamp);
      return;
    }
    if (event.key.length !== 1) return;
    if (modifiers & CONTROL) {
      event.preventDefault();
      this.setControl(false);
      this.on.event(key({ Char: event.key.toLowerCase() }, modifiers & ~SHIFT, event.repeat), this.stamp);
    } else if (event.altKey && /^Key[BDF]$/.test(event.code)) {
      // Word keys; other Option letters type their own characters.
      event.preventDefault();
      this.on.event(key({ Char: event.code.slice(3).toLowerCase() }, ALT, event.repeat), this.stamp);
    }
    // Plain letters come as `beforeinput`, after the keyboard layout.
  }

  #beforeInput(event) {
    if (event.isComposing || this.composing) return;
    const stamp = this.#recent(event);
    const { inputType, data } = event;
    if (inputType === "insertText" && data) {
      event.preventDefault();
      this.#typed(data, stamp);
    } else if (inputType === "insertLineBreak" || inputType === "insertParagraph") {
      event.preventDefault();
      this.on.event(key("Enter"), stamp);
    } else if (inputType === "deleteContentBackward") {
      event.preventDefault();
      this.on.event(key("Backspace"), stamp);
    } else if (inputType === "deleteWordBackward") {
      event.preventDefault();
      this.on.event(key("Backspace", ALT), stamp);
    }
  }

  /** A software keyboard may send text without a key event. */
  #recent(event) {
    const at = this.#at(event);
    return at - this.stamp < 50 ? this.stamp : at;
  }

  #typed(data, stamp) {
    if (this.controlNext && data.length === 1) {
      this.setControl(false);
      this.on.event(key({ Char: data.toLowerCase() }, CONTROL), stamp);
    } else {
      this.on.event(text(data), stamp);
    }
  }

  /** Whatever still got into the text area is typed text. */
  #input(event) {
    if (event.isComposing || this.composing) return;
    // The end of a composition already gave this text.
    if (/^insert(FromComposition|CompositionText)$/.test(event.inputType)) return;
    const added = this.area.value.replaceAll(SENTINEL, "");
    this.#rest();
    if (added) this.#typed(added, this.#recent(event));
  }

  #compositionStart() {
    this.composing = true;
  }

  #compositionUpdate(event) {
    this.on.marked(event.data ?? "");
  }

  #compositionEnd(event) {
    if (!this.composing) return;
    this.composing = false;
    this.on.marked("");
    // Some engines write the text once more right after the end.
    this.area.value = "";
    if (event.data) this.on.event(text(event.data), this.#recentCommit());
    setTimeout(() => !this.composing && this.#rest(), 0);
  }

  /** A commit is timed from the key that made it, if that was just now. */
  #recentCommit() {
    const now = performance.now();
    return now - this.stamp < 50 ? this.stamp : now;
  }

  #paste(event) {
    event.preventDefault();
    const pasted = event.clipboardData?.getData("text/plain");
    if (pasted) this.on.event({ Paste: pasted }, this.#at(event));
  }
}
