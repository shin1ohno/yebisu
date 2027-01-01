//! A command line as the simple commands it consists of, for the list of
//! risks. It follows a shell where that decides what is a command: quotes,
//! comments, substitutions and the text of a here-document. What a shell
//! would refuse is read as if its quotes were letters, so that nothing
//! behind an apostrophe goes unread.

/// A word, and whether quotes held more than one word together.
#[derive(Debug, PartialEq)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) phrase: bool,
}

/// One program with its words.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Simple {
    pub(super) words: Vec<Word>,
    /// The sign it ends with: `|` hands what it writes to the next one.
    pub(super) end: char,
    /// The here-document it reads.
    pub(super) fed: String,
}

/// The text comes from a terminal: a program may write any nonsense there. No
/// person nests commands deeper than this, nor writes more here-documents in
/// a row.
const DEPTH: usize = 4;

#[derive(Default)]
struct Reader {
    text: Vec<char>,
    at: usize,
    /// How many substitutions this text stands in.
    depth: usize,
    /// A bracket that nothing closes was looked for once.
    unclosed: bool,
    word: String,
    /// Quotes stood in the word.
    quoted: bool,
    words: Vec<Word>,
    all: Vec<Simple>,
    /// The words that end the here-documents of this row, and the place of
    /// the command each is for.
    documents: Vec<(String, usize)>,
}

/// The commands of `line`; those in a substitution stand before the one they
/// are a part of.
pub(super) fn commands(line: &str) -> Vec<Simple> {
    commands_at(line, 0)
}

fn commands_at(line: &str, depth: usize) -> Vec<Simple> {
    let mut reader = Reader {
        text: line.chars().collect(),
        depth,
        ..Reader::default()
    };
    while let Some(c) = reader.next() {
        reader.take(c);
    }
    reader.end_command('\n');
    reader.all
}

impl Reader {
    fn next(&mut self) -> Option<char> {
        let c = self.text.get(self.at).copied();
        self.at += usize::from(c.is_some());
        c
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn take(&mut self, c: char) {
        match (c, self.peek()) {
            ('\\', Some(next)) => {
                self.at += 1;
                // A line that goes on below.
                if next != '\n' {
                    self.word.push(next);
                }
            }
            ('\'', _) => match self.find('\'') {
                Some(end) => {
                    self.quoted = true;
                    self.word.extend(&self.text[self.at..end]);
                    self.at = end + 1;
                }
                None => self.word.push(c),
            },
            ('"', _) => self.double(),
            // `$'it\'s'`, and a text in another language.
            ('$', Some('\'')) if let Some((text, end)) = self.escaped(self.at) => {
                self.quoted = true;
                self.word.push_str(&text);
                self.at = end;
            }
            ('$', Some('"')) => {}
            ('`', _) => match self.find('`') {
                Some(end) => self.inner(end),
                None => self.end_command(c),
            },
            ('$' | '<' | '>', Some('(')) => match self.closing(self.at) {
                Some(end) => {
                    self.word.push(c);
                    self.word.push('(');
                    self.at += 1;
                    self.inner(end);
                }
                None => self.word.push(c),
            },
            // `${name}`
            ('$', Some('{')) => match self.find('}') {
                Some(end) => {
                    self.word.push(c);
                    self.word.extend(&self.text[self.at..=end]);
                    self.at = end + 1;
                }
                None => self.word.push(c),
            },
            ('#', _) if self.word.is_empty() && !self.quoted => {
                self.at = self.find('\n').unwrap_or(self.text.len());
            }
            ('<', Some('<')) => self.document(),
            // `2>&1` and `&> log` are no ends.
            ('&', next) if next == Some('>') || self.word.ends_with('>') => self.word.push(c),
            ('\n', _) => {
                self.end_command(c);
                self.read_documents();
            }
            ('{' | '}', _) if self.word.is_empty() => self.end_command(c),
            (';' | '|' | '&' | '(' | ')', _) => self.end_command(c),
            _ if c.is_whitespace() => self.end_word(),
            _ => self.word.push(c),
        }
    }

    /// The next place of `wanted`.
    fn find(&self, wanted: char) -> Option<usize> {
        (self.at..self.text.len()).find(|at| self.text[*at] == wanted)
    }

    /// The text of the quotes at `open` in which a backslash writes a sign,
    /// and the place behind them.
    fn escaped(&self, open: usize) -> Option<(String, usize)> {
        let mut text = String::new();
        let mut at = open + 1;
        loop {
            let c = *self.text.get(at)?;
            at += 1;
            match c {
                '\'' => return Some((text, at)),
                '\\' => {
                    let next = *self.text.get(at)?;
                    at += 1;
                    let (radix, most) = match next {
                        'x' => (16, 2),
                        'u' => (16, 4),
                        'U' => (16, 8),
                        '0'..='7' => (8, 3),
                        _ => {
                            text.push(match next {
                                'n' | 'r' => '\n',
                                't' => '\t',
                                next => next,
                            });
                            continue;
                        }
                    };
                    let from = if radix == 8 { at - 1 } else { at };
                    let digits = self.text[from..].iter().take(most);
                    let digits: String = digits.take_while(|c| c.is_digit(radix)).collect();
                    at = from + digits.len();
                    let sign = u32::from_str_radix(&digits, radix).ok();
                    text.extend(sign.and_then(char::from_u32));
                }
                c => text.push(c),
            }
        }
    }

    /// The bracket that closes the one at `open`.
    fn closing(&mut self, open: usize) -> Option<usize> {
        if self.unclosed {
            return None;
        }
        let mut depth = 0_usize;
        let mut quote = None;
        let mut at = open;
        while let Some(c) = self.text.get(at) {
            match (quote, c) {
                (Some('"') | None, '\\') => at += 1,
                (None, '$') if self.text.get(at + 1) == Some(&'\'') => {
                    at = self.escaped(at + 1).map_or(at, |(_, end)| end - 1);
                }
                (Some(mark), c) if mark == *c => quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(*c),
                (None, '(') => depth += 1,
                (None, ')') if depth <= 1 => return Some(at),
                (None, ')') => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        self.unclosed = true;
        None
    }

    /// Reads a substitution that goes up to `end` and keeps its text.
    fn inner(&mut self, end: usize) {
        let text: String = self.text[self.at..end].iter().collect();
        if self.depth < DEPTH {
            self.all.extend(commands_at(&text, self.depth + 1));
        }
        self.word.push_str(&text);
        self.word.push(self.text[end]);
        self.at = end + 1;
    }

    /// Text in double quotes: a backslash takes the next sign as it is, and a
    /// substitution is a command there too.
    fn double(&mut self) {
        let (start, before, found) = (self.at, self.word.len(), self.all.len());
        self.quoted = true;
        while let Some(c) = self.next() {
            match (c, self.peek()) {
                ('"', _) => return,
                ('\\', Some(next)) => {
                    self.at += 1;
                    if next != '\n' {
                        self.word.push(next);
                    }
                }
                ('$', Some('(')) if let Some(end) = self.closing(self.at) => {
                    self.word.push_str("$(");
                    self.at += 1;
                    self.inner(end);
                }
                ('`', _) if let Some(end) = self.find('`') => {
                    self.word.push(c);
                    self.inner(end);
                }
                _ => self.word.push(c),
            }
        }
        // Nothing closes them.
        self.at = start;
        self.word.truncate(before);
        self.word.push('"');
        self.all.truncate(found);
        self.quoted = false;
    }

    /// `<<'EOF'`: the rows below are text up to that word. `<<<` is not one.
    fn document(&mut self) {
        self.at += 1;
        if self.peek() == Some('<') {
            self.at += 1;
            return self.end_word();
        }
        self.end_word();
        let row = &self.text[self.at..];
        let row = &row[..row.iter().position(|c| *c == '\n').unwrap_or(row.len())];
        let start = row.iter().take_while(|c| matches!(c, '-' | ' ')).count();
        let ends = |c: &char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | ')' | '<' | '>');
        let length = row[start..].iter().take_while(|c| !ends(c)).count();
        let name: String = row[start..start + length].iter().collect();
        let name = name.replace(['\'', '"', '\\'], "");
        self.at += start + length;
        if !name.is_empty() && self.documents.len() < DEPTH {
            self.documents.push((name, self.all.len()));
        }
    }

    /// Below a row with here-documents: their text, when its end is there.
    fn read_documents(&mut self) {
        for (name, command) in std::mem::take(&mut self.documents) {
            let rest: String = self.text[self.at..].iter().collect();
            let mut length = 0;
            let mut rows = rest.split_inclusive('\n');
            let ends = rows.any(|row| {
                length += row.chars().count();
                row.trim() == name
            });
            if let Some(command) = self.all.get_mut(command).filter(|_| ends) {
                let end = self.at + length;
                command.fed.extend(&self.text[self.at..end]);
                self.at = end;
            }
        }
    }

    fn end_word(&mut self) {
        let text = std::mem::take(&mut self.word);
        let phrase = std::mem::take(&mut self.quoted) && text.contains(char::is_whitespace);
        if !text.is_empty() {
            self.words.push(Word { text, phrase });
        }
    }

    fn end_command(&mut self, end: char) {
        self.end_word();
        if !self.words.is_empty() {
            self.all.push(Simple {
                words: std::mem::take(&mut self.words),
                end,
                fed: String::new(),
            });
        }
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
