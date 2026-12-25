//! Where typing may be drawn before the server shows it: the rules for
//! shells, line editors and the questions that commands ask.
//!
//! A terminal never says that it will not echo, so everything here is a list
//! of what is known to echo. The list is short on purpose:
//!
//! - a line editor is reading: bracketed paste is on, and the prompt is one
//!   that has shown an echo, or the first one of a known shell;
//! - without that hint (Herdr 1, tmux), a prompt that ends like a shell's and
//!   was there before the first command, or came back after a line that
//!   showed its typing; behind a command that could ask with the same
//!   prompt, after an echo on this very line;
//! - behind ssh and its like, a shell's prompt while bracketed paste is on;
//! - a prompt that only one program draws (`>>> `), after an echo in this
//!   very run of it.
//!
//! Anything else, and anything that mentions a secret, draws nothing. So do
//! the questions of commands (`Name: `) and a row without a prompt, as `cat`
//! reads it: the kernel echoes there until the moment a program asks for a
//! password, and that moment is seen only a round trip later.

use crate::{
    grid::Grid,
    learn::{Prompt, asks_secrets, carries},
    line::Line,
    shell::base_name,
    unfinished::Open,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// The server looks for a new foreground program every half second, so its
/// name may be the last one's for this long.
const NAME_LAGS: Duration = Duration::from_millis(1000);

/// How far typing behind a prompt is trusted, weakest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Trust {
    /// Draw nothing, whatever was seen.
    #[default]
    Never,
    /// Draw once an echo was seen on this very line.
    Echo,
    /// Draw as soon as this prompt has ever shown an echo.
    Memory,
    /// Draw at once.
    Known,
}

/// The program in front, as far as its name can be believed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Front {
    name: Option<String>,
    pub(crate) bracketed: Option<bool>,
    pub(crate) alternate: Option<bool>,
    /// Counts the changes of program: what one run of a program showed says
    /// nothing about the next.
    run: u64,
    /// When this run began, and whether its name came since then.
    since: Duration,
    named: bool,
    /// When the newest key was pressed that the server is known to have had.
    answered: Duration,
    /// When the first submit was pressed since the engine was made.
    pub(crate) submitted: Option<Duration>,
    /// The prompt behind which the line submitted last showed its typing.
    pub(crate) candidate: Option<u64>,
    /// This run of `node` greeted the user as its prompt does.
    greeted: bool,
    /// What the lines submitted to this shell left open.
    pub(crate) open: Open,
    /// The line submitted last may read silently with the shell's own line
    /// editor (`read -es`), which looks like the shell's prompt.
    pub(crate) wary: bool,
    /// The line submitted last started something that could ask.
    pub(crate) asked: bool,
    /// Lines ended or were left since bracketed paste was turned on.
    pub(crate) used: bool,
    /// Another program came to the front since then.
    renamed: bool,
}

impl Front {
    /// Takes the hint that came with a screen.
    pub(crate) fn hear(
        &mut self,
        now: Duration,
        name: Option<&str>,
        bracketed: Option<bool>,
        alternate: Option<bool>,
    ) {
        let turned = bracketed != self.bracketed || alternate != self.alternate;
        let renamed = self.name.as_deref() != name;
        if turned || renamed {
            self.run += 1;
        }
        // The greeting comes before the name.
        if turned || renamed && self.name() == Some("node") {
            self.greeted = false;
        }
        if turned {
            self.since = now;
            self.named = false;
            self.used = false;
            self.renamed = false;
        }
        if renamed {
            self.name = name.map(str::to_owned);
            self.named = true;
            self.renamed = !turned;
        }
        (self.bracketed, self.alternate) = (bracketed, alternate);
    }

    /// The server had a key that was pressed at `pressed`.
    pub(crate) fn answer(&mut self, pressed: Duration) {
        self.answered = self.answered.max(pressed);
    }

    /// The program's name, without a directory.
    pub(crate) fn name(&self) -> Option<&str> {
        self.name.as_deref().map(base_name)
    }

    pub(crate) fn is_shell(&self) -> bool {
        matches!(
            self.name(),
            Some("bash" | "dash" | "fish" | "ksh" | "sh" | "zsh")
        )
    }

    /// Whether bracketed paste says that an editor reads behind `text`, which
    /// is no shell's prompt. Editors turn it off with every line they return;
    /// only a shell's own is moved by what others print.
    fn vouches(&self, text: &str) -> bool {
        self.is_shell() && !self.renamed || !self.used && !text.trim().is_empty()
    }

    /// Another program came to the front, and bracketed paste is still as the
    /// one before left it.
    pub(crate) fn doubtful(&self) -> bool {
        self.renamed
    }

    /// A line editor at the other end of a connection reads. After a loss of
    /// the connection bracketed paste stays on, so that alone says nothing.
    pub(crate) fn remote(&self) -> bool {
        self.name().is_some_and(carries)
            && self.bracketed == Some(true)
            && self.alternate == Some(false)
    }

    /// Whether the program in front asks for secrets whatever stands on the
    /// screen.
    pub(crate) fn asks(&self) -> bool {
        let name = self.name();
        name.is_some_and(asks_secrets) && !self.remote() || self.cut_off()
    }

    /// It passes the keys on, and nothing says that an editor reads them.
    fn cut_off(&self) -> bool {
        self.name().is_some_and(carries) && !self.remote()
    }

    /// The name is this run's and not the one before it.
    fn sure(&self) -> bool {
        self.named || self.answered >= self.since + NAME_LAGS
    }

    /// Multiplexers use the other screen, but what is typed in
    /// them goes to a prompt like any other.
    fn nested(&self) -> bool {
        self.name()
            .is_some_and(|name| matches!(name, "screen" | "zellij") || name.starts_with("tmux"))
    }

    /// An editor, which draws its own window.
    fn is_editor(&self) -> bool {
        const EDITORS: [&str; 11] = [
            // keep-sorted start
            "emacs", "hx", "kak", "micro", "nano", "nvim", "pico", "vi", "view", "vim",
            "vimdiff",
            // keep-sorted end
        ];
        self.name().is_some_and(|name| EDITORS.contains(&name))
    }

    /// Whether the rules here decide about a line that is not in an agent's
    /// box. Full-screen programs and editors have their own.
    pub(crate) fn governs(&self) -> bool {
        // Without the other screen it is an editor's no more: the name of
        // the one before it lasts for a moment.
        let editor = self.is_editor() && self.alternate != Some(false);
        let agent = matches!(self.name(), Some("claude" | "codex"));
        !editor && !agent && (self.alternate != Some(true) || self.nested())
    }

    /// Bracketed paste, where it tells about the program that reads: a
    /// multiplexer keeps it as it likes.
    fn reading(&self) -> Option<bool> {
        if self.nested() { None } else { self.bracketed }
    }

    /// Nothing says whether a line editor reads: Herdr 1, or a multiplexer.
    pub(crate) fn untold(&self) -> bool {
        self.reading().is_none()
    }

    /// Whether a line editor says that it reads.
    pub(crate) fn editing(&self) -> bool {
        self.reading() == Some(true)
    }
}

/// What the prompt before `line`'s editable part allows. `hardware`: the
/// caret is the terminal's own cursor.
pub(crate) fn judge(front: &mut Front, grid: &Grid, line: &Line, y: u16, hardware: bool) -> Prompt {
    let text: String = line
        .glyphs
        .iter()
        .take(line.floor)
        .map(|glyph| glyph.sym.as_str())
        .collect();
    let mut hasher = DefaultHasher::new();
    let remote = front.remote();
    (front.reading(), front.alternate, hardware, remote).hash(&mut hasher);
    skeleton(&text).hash(&mut hasher);
    let run = front.run;
    let mut id = hasher.clone();
    let prompt = |trust, id: DefaultHasher| Prompt {
        id: id.finish(),
        trusted: trust == Trust::Memory,
        trust: Some(trust),
    };
    let hides = match front.reading() {
        // A shell's prompt may show a directory with any name.
        Some(true) => secret(&skeleton(&text).join(" ")) || text.contains("[sudo"),
        _ => secret(&text),
    };
    if hides || front.asks() {
        return prompt(Trust::Never, id);
    }
    if !hardware {
        // A caret that a program paints itself is a form's, and a form may
        // ask for anything.
        return prompt(Trust::Echo, id);
    }
    let shell = shellish(&text);
    front.greeted |= matches!(text.as_str(), "> ") && greets(grid, y);
    let trust = match front.reading() {
        // Only what no question looks like: the kernel echoes on an empty
        // row while the connection comes back.
        Some(true) if remote && (!shell || common(&text)) => Trust::Never,
        Some(true) if front.is_editor() => Trust::Echo,
        // It stays on when a connection breaks. Then the kernel echoes, on a
        // row of its own, until something asks for a password there.
        Some(true) if !shell && !python(&text) && !front.vouches(&text) => Trust::Never,
        // The line before is not finished: the shell reads on, whatever its
        // name is by now.
        Some(true) if front.open.is_open() && goes_on(&text) => Trust::Known,
        // No other program asks like Python.
        Some(true) if python(&text) => Trust::Known,
        Some(true) if text.is_empty() || common(&text) || asks(&text) => Trust::Echo,
        // A name that comes late may be the shell's still; a prompt without
        // a sign is one only there.
        Some(true) if front.wary || !shell && !front.is_shell() => Trust::Echo,
        Some(true) if front.submitted.is_none() && shell && front.is_shell() => Trust::Known,
        Some(true) => Trust::Memory,
        Some(false) if one_of_a_kind(front, &text) => {
            run.hash(&mut id);
            Trust::Memory
        }
        None if shell && !common(&text) && !front.wary => Trust::Memory,
        _ => Trust::Never,
    };
    prompt(trust, id)
}

/// Whether `line` may start something that asks: all but what the shell does
/// itself, and a few programs that never read the terminal.
pub(crate) fn may_ask(line: &str) -> bool {
    let Some(first) = line.split_whitespace().next() else {
        return false;
    };
    let known = [
        "cd", "clear", "date", "echo", "history", "ls", "pwd", "uname", "which",
    ];
    !known.contains(&first) || line.contains(['`', '$', '&', '|', ';', '(', '<'])
}

/// A question rather than a prompt.
pub(crate) fn asks(text: &str) -> bool {
    text.trim_end().ends_with([':', '?', '：', '？'])
}

/// The prompt with which bash and zsh ask for the rest of a command.
fn goes_on(text: &str) -> bool {
    let words = ["", "bquote", "dquote", "heredoc", "pipe", "quote"];
    text.strip_suffix("> ").is_some_and(|open| {
        open.split(' ')
            .all(|word| words.contains(&word) || word.starts_with("cmd"))
    })
}

/// Node's prompt says hello before it asks for the first time.
fn greets(grid: &Grid, y: u16) -> bool {
    y.checked_sub(1)
        .is_some_and(|above| grid.row_text(above) == "Type \".help\" for more information.")
}

/// Python indents the next line of a block itself.
fn python(text: &str) -> bool {
    let after = text
        .strip_prefix(">>> ")
        .or_else(|| text.strip_prefix("... "));
    after.is_some_and(|indent| indent.trim().is_empty())
}

/// A place to type that only one program makes, and that always echoes.
fn one_of_a_kind(front: &Front, text: &str) -> bool {
    match front.name().filter(|_| front.sure()) {
        Some(name) if name.starts_with("python") => python(text),
        // Any script may ask with `> `.
        Some("node") => front.greeted && matches!(text, "> " | "... " | "| "),
        _ => false,
    }
}

const SIGILS: &str = "$%#>❯›»λ➜→▶⟩✗✘⚡\u{e0b0}\u{e0b1}\u{e0b4}\u{e0bc}";

/// The last character of a prompt that ends in one.
pub(crate) fn sigil(text: &str) -> Option<char> {
    let last = text.trim_end().chars().next_back()?;
    SIGILS.contains(last).then_some(last)
}

/// A shell's prompt: it ends in a sign, or begins with one that stands alone
/// (`➜  demo git:(main) `).
fn shellish(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    let mut letters = first.chars();
    let alone = letters.next().is_some_and(|c| "❯λ➜→▶".contains(c)) && letters.next().is_none();
    sigil(text).is_some() || alone
}

/// A prompt so plain that any program could ask with it.
fn common(text: &str) -> bool {
    let text = text.trim();
    matches!(sigil(text), Some('>' | '›' | '»' | '→' | '▶' | '⟩')) && text.chars().count() < 3
        || text == "read>"
}

/// Whether the prompt names something that must not be seen.
pub(crate) fn secret(text: &str) -> bool {
    const WORDS: &[&str] = &[
        // keep-sorted start
        "[sudo",
        "api key",
        "api-key",
        "apikey",
        "authenticat",
        "contraseña",
        "credential",
        "hasło",
        "lösenord",
        "mot de passe",
        "one-time",
        "otp",
        "parola",
        "passcode",
        "passphrase",
        "passwd",
        "password",
        "passwort",
        "pin",
        "private key",
        "secret",
        "senha",
        "token",
        "verification",
        "wachtwoord",
        "пароль",
        "パスワード",
        "密码",
        "密碼",
        "暗号",
        "暗証",
        "秘密",
        "鍵",
        "비밀번호",
        "암호",
        // keep-sorted end
    ];
    let text = text.to_lowercase();
    WORDS.iter().any(|word| {
        // A short word inside another one (`shopping`) means nothing.
        text.match_indices(word).any(|(at, _)| {
            word.len() > 3 || {
                let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                let (before, after) = (text.get(..at), text.get(at + word.len()..));
                !letter(before.and_then(|text| text.chars().next_back()))
                    && !letter(after.and_then(|text| text.chars().next()))
            }
        })
    })
}

/// The parts of a prompt that stay when the directory, the time or a number
/// in it changes: those are only told to be there.
fn skeleton(text: &str) -> Vec<&str> {
    let trimmed = text.trim_end();
    let sign = sigil(trimmed).map_or(0, char::len_utf8);
    let (body, sign) = trimmed.split_at(trimmed.len() - sign);
    let kind = |part| match part {
        part if str::contains(part, ['/', '~']) => "/",
        part if part.chars().all(|c| c.is_ascii_digit() || ".,".contains(c)) => "0",
        part => part,
    };
    let mut parts: Vec<&str> = body
        .split(|c: char| c.is_whitespace() || matches!(c, ':' | '[' | ']' | '(' | ')'))
        .filter(|part| !part.is_empty())
        .map(kind)
        .collect();
    parts.push(sign);
    parts.push(if text.len() > trimmed.len() { " " } else { "" });
    parts
}

/// Characters that prompts draw in place of what is typed.
pub(crate) fn mask(c: char) -> bool {
    matches!(
        c,
        '*' | '#' | '.' | '·' | '•' | '∙' | '●' | '○' | '◦' | '▪' | '■' | '█' | '＊'
    )
}

#[cfg(test)]
#[path = "trust_tests.rs"]
mod tests;
