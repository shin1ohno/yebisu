//! Facts have words in them too: a token in a title, a password in an argument
//! vector, a key in a label. They are taken out as one text, which is masked
//! like output, and put back.

use yebisu_recall::model::{Event, Foreground};

/// Calls `visit` with every text of `event` a program or a person chose, and
/// what comes after it in the joined text. Arguments stay on one line, so that
/// `--password` and the word after it are read together. Identities that the
/// core made are left alone.
fn visit(event: &mut Event, visit: &mut impl FnMut(&mut String, After)) {
    let foreground = |program: &mut Foreground, visit: &mut dyn FnMut(&mut String, After)| {
        visit(&mut program.name, After::Line);
        arguments(&mut program.argv, visit);
        visit(&mut program.cwd, After::Line);
    };
    match event {
        Event::Record(record) => {
            visit(&mut record.session, After::Line);
            if let Some(name) = &mut record.name {
                visit(name, After::Line);
            }
            arguments(&mut record.argv, visit);
            visit(&mut record.cwd, After::Line);
            let labels = std::mem::take(&mut record.labels);
            for (mut key, mut value) in labels {
                visit(&mut key, After::Sign);
                visit(&mut value, After::Line);
                record.labels.insert(key, value);
            }
        }
        Event::Title(title) => visit(title, After::Line),
        Event::Status(Some(status)) => {
            for text in [
                &mut status.app,
                &mut status.state,
                &mut status.msg,
                &mut status.title,
            ] {
                visit(text, After::Line);
            }
            if let Some(kind) = &mut status.kind {
                visit(kind, After::Line);
            }
        }
        Event::Foreground(Some(program)) => foreground(program, visit),
        Event::Ended { reason, .. } => visit(reason, After::Line),
        _ => {}
    }
}

fn arguments(argv: &mut [String], visit: &mut dyn FnMut(&mut String, After)) {
    let last = argv.len().saturating_sub(1);
    for (at, argument) in argv.iter_mut().enumerate() {
        // As a shell writes it: where an argument with blanks ends is known.
        let quoted = argument.contains(char::is_whitespace);
        visit(
            argument,
            match (at == last, quoted) {
                (true, false) => After::Line,
                (true, true) => After::QuotedLine,
                (false, false) => After::Argument,
                (false, true) => After::Quoted,
            },
        );
    }
}

/// What follows a text in the joined one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    Line,
    Sign,
    Argument,
    /// The same, with quotes around the text.
    Quoted,
    QuotedLine,
}

impl After {
    fn quoted(self) -> bool {
        matches!(self, Self::Quoted | Self::QuotedLine)
    }

    fn sign(self) -> char {
        match self {
            Self::Line | Self::QuotedLine => '\n',
            Self::Sign => '=',
            Self::Argument | Self::Quoted => ' ',
        }
    }

    /// A character of the text as it stands in the joined one, where a line
    /// end would part a value from its label, and a quote would end it.
    fn shown(self, character: char) -> char {
        match character {
            '\n' | '\r' => ' ',
            '"' if self.quoted() => '\'',
            other => other,
        }
    }
}

/// The words of `event`, one line per text; empty when it has none.
pub(super) fn take_out(event: &mut Event) -> String {
    let mut words = String::new();
    visit(event, &mut |text, after| {
        let quote = if after.quoted() { "\"" } else { "" };
        words.push_str(quote);
        words.extend(text.chars().map(|character| after.shown(character)));
        words.push_str(quote);
        words.push(after.sign());
    });
    words
}

/// Writes masked `words` back. They have the lengths they had.
pub(super) fn put_back(event: &mut Event, words: &[u8]) {
    let mut at = 0;
    visit(event, &mut |text, after| {
        let quote = usize::from(after.quoted());
        at += quote;
        let masked = words
            .get(at..at + text.len())
            .and_then(|bytes| std::str::from_utf8(bytes).ok());
        at += text.len() + quote + 1;
        match masked {
            Some(masked) => {
                // Only what was covered changes; line ends and quotes stay.
                let kept: String = text
                    .chars()
                    .zip(masked.chars())
                    .map(|(was, now)| if now == after.shown(was) { was } else { now })
                    .collect();
                *text = kept;
            }
            None => *text = "*".repeat(text.len()),
        }
    });
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
