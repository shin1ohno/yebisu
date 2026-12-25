//! Facts have words in them too: a token in a title, a password in an argument
//! vector, a key in a label. They are taken out as one text, which is masked
//! like output, and put back.

use yebisu_recall::model::{Event, Foreground};

/// Calls `visit` with every text of `event` a program or a person chose, and
/// what comes after it in the joined text. Arguments stay on one line, so that
/// `--password` and the word after it are read together. Identities that the
/// core made are left alone.
fn visit(event: &mut Event, visit: &mut impl FnMut(&mut String, char)) {
    let foreground = |program: &mut Foreground, visit: &mut dyn FnMut(&mut String, char)| {
        visit(&mut program.name, '\n');
        arguments(&mut program.argv, visit);
        visit(&mut program.cwd, '\n');
    };
    match event {
        Event::Record(record) => {
            visit(&mut record.session, '\n');
            if let Some(name) = &mut record.name {
                visit(name, '\n');
            }
            arguments(&mut record.argv, visit);
            visit(&mut record.cwd, '\n');
            let labels = std::mem::take(&mut record.labels);
            for (mut key, mut value) in labels {
                visit(&mut key, '=');
                visit(&mut value, '\n');
                record.labels.insert(key, value);
            }
        }
        Event::Title(title) => visit(title, '\n'),
        Event::Status(Some(status)) => {
            for text in [
                &mut status.app,
                &mut status.state,
                &mut status.msg,
                &mut status.title,
            ] {
                visit(text, '\n');
            }
            if let Some(kind) = &mut status.kind {
                visit(kind, '\n');
            }
        }
        Event::Foreground(Some(program)) => foreground(program, visit),
        Event::Ended { reason, .. } => visit(reason, '\n'),
        _ => {}
    }
}

fn arguments(argv: &mut [String], visit: &mut dyn FnMut(&mut String, char)) {
    let last = argv.len().saturating_sub(1);
    for (at, argument) in argv.iter_mut().enumerate() {
        visit(argument, if at == last { '\n' } else { ' ' });
    }
}

/// The words of `event`, one line per text; empty when it has none.
pub(super) fn take_out(event: &mut Event) -> String {
    let mut words = String::new();
    visit(event, &mut |text, after| {
        // A line end inside a text would split a value from its label.
        words.extend(text.chars().map(|c| if c == '\n' { ' ' } else { c }));
        words.push(after);
    });
    words
}

/// Writes masked `words` back. They have the lengths they had.
pub(super) fn put_back(event: &mut Event, words: &[u8]) {
    let mut at = 0;
    visit(event, &mut |text, after| {
        let masked = words
            .get(at..at + text.len())
            .and_then(|bytes| std::str::from_utf8(bytes).ok());
        at += text.len() + after.len_utf8();
        match masked {
            Some(masked) => {
                // Only what was covered changes; line ends stay.
                let kept: String = text
                    .chars()
                    .zip(masked.chars())
                    .map(|(was, now)| if was == '\n' && now == ' ' { was } else { now })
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
