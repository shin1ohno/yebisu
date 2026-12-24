# Sourced by vim, nvim and nano: the text files they open.
lab_text_files() {
  cat >"$work/code.py" <<'PY'
import sys


def confirm(screen, guess):
    """True when every guessed cell is on the screen."""
    for cell in guess.cells:
        if screen[cell.row][cell.column] != cell.text:
            return False
    return True


if __name__ == "__main__":
    print(confirm(sys.argv, []))
PY
  cat >"$work/prose.md" <<'MD'
# Typing over a slow line

A person types ahead of the screen. The screen must keep up, and it must never show a letter that the program did not take.

- first item
- second item

日本語の確定文字は、一度に数文字ずつ届きます。
MD
}
