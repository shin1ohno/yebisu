// Turns what the keyboard, an input method or the on-screen keys do into the
// app's own input events. One Japanese commit is one text event.
//
// The text area always holds a few invisible characters with the caret behind
// them: iPadOS repeats a held delete key only while there is something to
// delete, and asks for whole words after a while. Every edit is prevented, so
// they stay.

const FILL = "\u200b".repeat(8);
const SHIFT = 1;
const CONTROL = 2;
const ALT = 4;
/** An event this soon after a key went down belongs to that key. */
const SAME_KEY_MS = 50;

const NAMED = {
  ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", ArrowUp: "Up",
  Backspace: "Backspace", Delete: "Delete", End: "End", Enter: "Enter", Escape: "Esc",
  Home: "Home", Insert: "Insert", PageDown: "PageDown", PageUp: "PageUp", Tab: "Tab",
  // The names some versions of Safari on iPadOS give to hardware keys.
  UIKeyInputDownArrow: "Down", UIKeyInputEnd: "End", UIKeyInputEscape: "Esc", UIKeyInputHome: "Home",
  UIKeyInputLeftArrow: "Left", UIKeyInputPageDown: "PageDown", UIKeyInputPageUp: "PageUp",
  UIKeyInputRightArrow: "Right", UIKeyInputUpArrow: "Up",
};

/** What the "smart" punctuation of iPadOS makes of a typed character. */
const SMART = { "\u2018": "'", "\u2019": "'", "\u201c": '"', "\u201d": '"', "\u2013": "-", "\u2014": "-" };

/** Edits that a software keyboard asks for by name, as the keys that do them. */
const EDITS = {
  deleteContentBackward: ["Backspace", 0],
  deleteContentForward: ["Delete", 0],
  deleteHardLineBackward: [{ Char: "u" }, CONTROL],
  deleteSoftLineBackward: [{ Char: "u" }, CONTROL],
  deleteSoftLineForward: [{ Char: "k" }, CONTROL],
  deleteHardLineForward: [{ Char: "k" }, CONTROL],
  deleteWordBackward: ["Backspace", ALT],
  deleteWordForward: [{ Char: "d" }, ALT],
  insertLineBreak: ["Enter", 0],
  insertParagraph: ["Enter", 0],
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
    /** A commit was just given; the text area is emptied next. */
    this.settling = false;
    this.controlNext = false;
    /** The last key that went down: when, and which character it is. */
    this.stamp = -Infinity;
    this.pressed = "";
    this.#rest();
    const listen = (name, handler) => area.addEventListener(name, (event) => handler.call(this, event));
    listen("keydown", this.#keydown);
    listen("beforeinput", this.#beforeInput);
    listen("input", this.#input);
    listen("compositionstart", this.#compositionStart);
    listen("compositionupdate", this.#compositionUpdate);
    listen("compositionend", this.#compositionEnd);
    listen("paste", this.#paste);
    listen("focus", () => this.composing || this.#rest());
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
    if (this.area.value !== FILL) this.area.value = FILL;
    this.area.setSelectionRange(FILL.length, FILL.length);
  }

  /** The moment an event happened, when the browser gives a sane one. */
  #at(event) {
    const now = performance.now();
    const stamp = event.timeStamp;
    return stamp > 0 && stamp <= now && now - stamp < 1000 ? stamp : now;
  }

  /** The moment of the key behind an event that is not a key event. */
  #keyTime(at) {
    return at - this.stamp < SAME_KEY_MS ? this.stamp : at;
  }

  #keydown(event) {
    this.stamp = this.#at(event);
    this.pressed = event.key;
    // Keys the input method handles itself: its text comes as a commit.
    if (event.isComposing || this.composing || event.keyCode === 229) return;
    if (event.metaKey) {
      // Command and period is Escape on an iPad keyboard without that key.
      if (event.key !== "." || event.ctrlKey || event.altKey) return;
      event.preventDefault();
      this.on.event(key("Esc"), this.stamp);
      return;
    }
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
    const { inputType } = event;
    // These two carry the text of a composition or a paste, which have their
    // own events.
    if (/Composition|^insertFromPaste$/.test(inputType)) return;
    const stamp = this.#keyTime(this.#at(event));
    event.preventDefault();
    const edit = EDITS[inputType];
    if (edit) {
      this.on.event(key(...edit), stamp);
    } else if (inputType === "insertText" || inputType === "insertReplacementText") {
      this.#typed(event.data ?? event.dataTransfer?.getData("text/plain") ?? "", stamp);
    }
    // Everything else (undo, formatting, drops) has no meaning in a terminal.
  }

  #typed(data, stamp) {
    if (!data) return;
    if (this.controlNext && data.length === 1) {
      this.setControl(false);
      this.on.event(key({ Char: data.toLowerCase() }, CONTROL), stamp);
      return;
    }
    // A plain quote or hyphen was pressed and something typographic came.
    const plain = SMART[data];
    const smart = plain !== undefined && this.pressed === plain && stamp === this.stamp;
    this.on.event(text(smart ? plain : data), stamp);
  }

  /** Whatever still got into the text area is typed text. */
  #input(event) {
    if (event.isComposing || this.composing) return;
    // The end of a composition already gave this text.
    if (this.settling || /Composition/.test(event.inputType)) return;
    const added = this.area.value.replaceAll("\u200b", "");
    this.#rest();
    this.#typed(added, this.#keyTime(this.#at(event)));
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
    if (event.data) this.on.event(text(event.data), this.#keyTime(performance.now()));
    // Not at once: some engines write the text once more right after the end.
    this.settling = true;
    setTimeout(() => {
      this.settling = false;
      if (!this.composing) this.#rest();
    }, 0);
  }

  #paste(event) {
    event.preventDefault();
    const pasted = event.clipboardData?.getData("text/plain");
    if (pasted) this.on.event({ Paste: pasted }, this.#at(event));
  }
}
