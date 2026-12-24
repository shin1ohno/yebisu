// The practice host's shell, as small as the first ten minutes need. The app has
// its own in Rust (crates/yebisu/src/device_check/practice); this one only lets
// the page behave alike.
const PROMPT = "$ ";

export class Shell {
  constructor() {
    this.lines = [];
    this.mode = "shell"; // shell, cat, edit, keys
    this.insert = false;
    this.input = [];
    this.at = 0;
    this.body = "";
  }
  print(text) {
    for (const line of text.split("\n")) this.lines.push(line);
    this.lines = this.lines.slice(-40);
  }
  prefix() {
    return this.mode === "shell" ? PROMPT : "";
  }
  // The line being edited and the cursor's place in it, in characters.
  current() {
    if (this.mode === "edit") {
      return { text: this.body, at: [...this.body].length, status: this.insert ? "-- INSERT --" : "NORMAL" };
    }
    return { text: this.prefix() + this.input.join(""), at: this.prefix().length + this.at, status: "" };
  }
  text(text) {
    if (this.mode === "keys") return this.print(JSON.stringify(text));
    if (this.mode === "edit") {
      if (this.insert) this.body += text;
      else if (text === "i") this.insert = true;
      else if (text === "q") this.leave();
      return;
    }
    const added = [...text];
    this.input.splice(this.at, 0, ...added);
    this.at += added.length;
  }
  key(chord, phase) {
    if (this.mode === "keys") {
      const kind = { down: "", repeat: ":2", up: ":3" }[phase];
      this.print(`${chord}${kind}`);
      if (chord === "q" && phase === "up") this.leave();
      return;
    }
    if (phase === "up") return;
    if (this.mode === "edit") {
      if (chord === "escape") this.insert = false;
      else if (chord === "backspace" && this.insert) this.body = [...this.body].slice(0, -1).join("");
      return;
    }
    if (chord === "backspace" && this.at > 0) this.input.splice(--this.at, 1);
    else if (chord === "left") this.at = Math.max(0, this.at - 1);
    else if (chord === "right") this.at = Math.min(this.input.length, this.at + 1);
    else if (chord === "ctrl-c") {
      this.print(`${this.prefix()}${this.input.join("")}^C`);
      this.clear();
      this.mode = "shell";
    } else if (chord === "enter") this.enter();
  }
  clear() {
    this.input = [];
    this.at = 0;
  }
  leave() {
    this.mode = "shell";
    this.clear();
  }
  enter() {
    const line = this.input.join("");
    this.print(this.prefix() + line);
    this.clear();
    if (this.mode === "cat") return this.print(line);
    this.run(line);
  }
  run(line) {
    const [name, ...rest] = line.trim().split(/\s+/);
    const quoted = line.match(/'([^']*)'/);
    const argument = quoted ? quoted[1] : rest.join(" ");
    if (!name) return;
    if (name === "cat") this.mode = "cat";
    else if (name === "echo") this.print(argument);
    else if (name === "printf") this.print(argument.replace(/\\n$/, "").replaceAll("\\n", "\n"));
    else if (name === "edit") {
      this.mode = "edit";
      this.insert = false;
      this.body = "";
    } else if (name === "keys") this.mode = "keys";
    else this.print(`${name}: command not found`);
  }
}
