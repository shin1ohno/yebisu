//! The editors' rules against what the real editors did.
use super::*;

/// Editor, key, line and caret before, line and caret after; one key each,
/// pressed in bash 5.2, zsh 5.9, fish 3.7, Node 22 and Python 3.13.
const CASES: &str = include_str!("shell_cases.tsv");

fn line(text: &str, caret: &str) -> Line {
    Line {
        glyphs: text
            .chars()
            .map(|c| Glyph::new(c.encode_utf8(&mut [0; 4]), Style::default(), false))
            .collect(),
        caret: caret.parse().unwrap_or_default(),
        ..Line::default()
    }
}

fn key(name: &str) -> Key {
    let (mods, name) = name.rsplit_once('+').unwrap_or(("", name));
    let mods = Mods {
        ctrl: mods == "ctrl",
        alt: mods == "alt",
        ..Mods::NONE
    };
    let named = match name {
        "backspace" => Named::Backspace,
        "delete" => Named::Delete,
        "end" => Named::End,
        "home" => Named::Home,
        "left" => Named::Left,
        "right" => Named::Right,
        letter => return Key::Chord(letter.chars().next().unwrap_or(' '), mods),
    };
    Key::Named(named, mods)
}

#[test]
fn keys_do_what_the_real_editors_did() {
    let mut known = 0;
    let mut wrong = Vec::new();
    for case in CASES.lines() {
        let fields: Vec<&str> = case.split('\t').collect();
        let [editor, name, text, caret, after, to] = fields.as_slice() else {
            wrong.push(case);
            continue;
        };
        let bracketed = Some(*editor != "node");
        let program = editor.replace("pyrepl", "python3");
        let Some(editor) = Editor::named(&program, bracketed) else {
            wrong.push(case);
            continue;
        };
        let state = State {
            line: line(text, caret),
            ghost: Vec::new(),
        };
        let key = key(name);
        let listed = editor == Editor::Zsh && *name == "ctrl+d";
        if !editor.knows(&key) || listed {
            continue;
        }
        known += 1;
        let next = press(editor, &state, &key, Style::default(), true).1;
        if next.map(|next| next.line) != Some(line(after, to)) {
            wrong.push(case);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
    assert!(known > 500, "{known} cases");
}

/// A key the user's own files may bind is not guessed.
#[test]
fn keys_that_depend_on_the_setup_are_not_known() {
    for name in ["home", "end", "delete", "ctrl+left"] {
        assert!(!Editor::Zsh.knows(&key(name)), "{name}");
        assert!(Editor::Bash.knows(&key(name)), "{name}");
    }
    assert!(!Editor::Tty.knows(&key("left")));
    assert!(!Editor::Bash.knows(&key("ctrl+t")));
}

#[test]
fn a_suggestion_is_taken_whole_or_by_words() {
    let suggested = |text: &str, ghost: &str| State {
        line: line(text, &text.len().to_string()),
        ghost: line(ghost, "0").glyphs,
    };
    let state = suggested("git", " status --short");
    for (editor, name, taken) in [
        (Editor::Fish, "right", " status --short"),
        (Editor::Fish, "ctrl+e", " status --short"),
        (Editor::Fish, "alt+f", " status"),
        (Editor::Zsh, "ctrl+f", " status --short"),
        (Editor::Zsh, "alt+f", " "),
    ] {
        let (edit, next) = press(editor, &state, &key(name), Style::default(), true);
        assert_eq!(edit, Some(Edit::Accept), "{name}");
        let text: String = next
            .iter()
            .flat_map(|next| &next.line.glyphs)
            .map(|glyph| glyph.sym.as_str())
            .collect();
        assert_eq!(text, format!("git{taken}"), "{editor:?} {name}");
    }
}

#[test]
fn the_kernel_erases_only_what_is_one_byte() {
    let wide = State {
        line: line("a語", "2"),
        ghost: Vec::new(),
    };
    let (_, next) = press(
        Editor::Tty,
        &wide,
        &key("backspace"),
        Style::default(),
        true,
    );
    assert_eq!(next, None);
}
