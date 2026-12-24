//! Reads a shell command far enough to name every program it starts, also
//! inside `$(...)`, backticks, loops and heredocs. It is a reader for POSIX
//! shells, bash and zsh, not a complete grammar: what it cannot follow it
//! refuses, and the caller treats a refusal as high risk.

use std::ops::Range;

/// Nested substitutions, expansions and groups; deeper commands are refused.
/// Each level also uses this program's own stack.
const MAX_DEPTH: usize = 48;
/// Words that stand before a command without being one.
const KEYWORDS: [&str; 13] = [
    "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!", "{", "}", "coproc",
];
/// Words that start a command made of commands. `coproc` takes a name only in
/// front of one of these.
const COMPOUNDS: [&str; 9] = [
    "if", "while", "until", "for", "select", "case", "{", "[[", "((",
];

/// One word after quote removal. Expansions stay visible as `$NAME` or `$()`.
#[derive(Clone, Debug, Default)]
pub(super) struct Word {
    pub text: String,
    /// The value depends on something only the shell knows.
    pub expands: bool,
    /// An unquoted `*`, `?`, `[` or `{`.
    pub pattern: bool,
    /// Contains `<(...)`: a file made of a program's output.
    pub fed: bool,
    quoted: bool,
}

impl Word {
    /// This word without any quotes.
    fn is(&self, text: &str) -> bool {
        !self.quoted && self.text == text
    }

    fn is_keyword(&self) -> bool {
        !self.quoted && KEYWORDS.contains(&self.text.as_str())
    }
}

/// One simple command.
#[derive(Clone, Debug, Default)]
pub(super) struct Simple {
    pub words: Vec<Word>,
    /// Files it writes through redirection.
    pub writes: Vec<Word>,
    /// Files it reads through redirection.
    pub reads: Vec<Word>,
    /// Heredocs and here-strings.
    pub input: Vec<Word>,
    /// The commands whose output is piped into this one.
    pub upstream: Range<usize>,
    /// The commands in its own words: `echo "$(date)"`.
    pub within: Range<usize>,
    /// Inside `>(...)`: it reads what the command around it writes.
    pub tapped: bool,
}

impl Simple {
    fn is_empty(&self) -> bool {
        self.words.is_empty() && self.writes.is_empty() && self.reads.is_empty()
    }
}

/// Every simple command of `text`, or `None` when it cannot be followed.
pub(super) fn read(text: &str) -> Option<Vec<Simple>> {
    let mut reader = Reader::new(text, 0);
    reader.list(None, None)?;
    Some(reader.commands)
}

/// Whether the line feed after `line` is escaped.
fn is_continued(line: &str) -> bool {
    let slashes = line.bytes().rev().take_while(|byte| *byte == b'\\');
    slashes.count() % 2 == 1
}

struct Heredoc {
    delimiter: String,
    /// `<<-`: leading tabs do not count.
    tabs: bool,
    /// An unquoted delimiter: `$(...)` in the body runs.
    expands: bool,
    owner: Option<usize>,
}

/// What is open around the command that is being read. A range stands for
/// commands by their numbers; the pipeline that a command is part of begins
/// where the range of its feed does.
#[derive(Default)]
struct Around {
    /// The commands whose output is piped into this one.
    feed: Range<usize>,
    /// The feed of every unfinished `{`, `if` and loop. All commands in such a
    /// group read the same input.
    groups: Vec<Range<usize>>,
    /// Where the pipeline of a `(...)` began that has just ended.
    closed: Option<usize>,
    /// How many commands were read before this one.
    before: usize,
    /// Unfinished `case` commands.
    cases: usize,
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    depth: usize,
    commands: Vec<Simple>,
    heredocs: Vec<Heredoc>,
}

impl Reader {
    fn new(text: &str, depth: usize) -> Self {
        Self {
            chars: text.chars().collect(),
            at: 0,
            depth,
            commands: Vec::new(),
            heredocs: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn after(&self, distance: usize) -> Option<char> {
        self.chars.get(self.at + distance).copied()
    }

    fn eat(&mut self, expected: char) -> bool {
        let found = self.peek() == Some(expected);
        self.at += usize::from(found);
        found
    }

    fn blanks(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t') => self.at += 1,
                Some('\\') if self.after(1) == Some('\n') => self.at += 2,
                _ => return,
            }
        }
    }

    /// Reads something nested. Every way to nest passes through here.
    fn deeper(&mut self, read: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        read(self)?;
        self.depth -= 1;
        Some(())
    }

    /// Commands up to `end`, or up to the end of the text. The output of `feed`
    /// is piped into all of them together.
    fn list(&mut self, end: Option<char>, feed: Option<Range<usize>>) -> Option<()> {
        self.deeper(|reader| reader.commands(end, feed))
    }

    fn commands(&mut self, end: Option<char>, feed: Option<Range<usize>>) -> Option<()> {
        let outer = std::mem::take(&mut self.heredocs);
        let mut simple = Simple::default();
        // A pipe is open, so a line feed does not end the pipeline.
        let mut piping = false;
        let mut around = Around {
            feed: feed.clone().unwrap_or(self.nothing()),
            before: self.commands.len(),
            ..Around::default()
        };
        loop {
            self.blanks();
            let Some(next) = self.peek() else {
                if end.is_some() {
                    return None;
                }
                self.finish(&mut simple, &mut around);
                break;
            };
            let mut ended = false;
            match next {
                '#' => {
                    while self.peek().is_some_and(|character| character != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => {
                    self.at += 1;
                    let open = piping && simple.is_empty() && around.closed.is_none();
                    if !open {
                        self.finish(&mut simple, &mut around);
                    }
                    self.heredoc_bodies()?;
                    ended = !open;
                }
                ';' => {
                    self.at += 1;
                    let clause = self.eat(';') || self.eat('&');
                    self.eat('&');
                    self.finish(&mut simple, &mut around);
                    if clause && around.cases > 0 {
                        self.clause(&mut around)?;
                    }
                    ended = true;
                }
                '&' if self.after(1) == Some('>') => {
                    self.at += 1;
                    self.redirect(&mut simple)?;
                }
                '&' => {
                    self.at += 1;
                    self.eat('&');
                    self.finish(&mut simple, &mut around);
                    ended = true;
                }
                '|' => {
                    self.at += 1;
                    self.finish(&mut simple, &mut around);
                    ended = self.eat('|');
                    piping = !ended;
                    self.eat('&');
                    around.feed.end = self.commands.len();
                }
                '(' if self.after(1) == Some('(') => {
                    self.at += 2;
                    self.arithmetic(&mut Word::default())?;
                }
                '(' if simple.words.is_empty() => {
                    self.at += 1;
                    let feed = Some(around.feed.clone()).filter(|feed| !feed.is_empty());
                    self.list(Some(')'), feed)?;
                    around.closed = Some(around.feed.start);
                }
                '(' => {
                    // `name()`: what follows is the body, read like any command.
                    self.at += 1;
                    self.blanks();
                    if !self.eat(')') {
                        return None;
                    }
                    simple = Simple::default();
                }
                ')' if end == Some(')') => {
                    self.at += 1;
                    self.finish(&mut simple, &mut around);
                    break;
                }
                ')' => return None,
                '<' | '>' if self.after(1) != Some('(') => self.redirect(&mut simple)?,
                _ => self.argument(&mut simple, &mut around)?,
            }
            if ended {
                piping = false;
                let group = around.groups.last().filter(|feed| !feed.is_empty());
                let outer = group.cloned().or(feed.clone());
                around.feed = outer.unwrap_or(self.nothing());
            }
        }
        if !self.heredocs.is_empty() {
            return None;
        }
        self.heredocs = outer;
        Some(())
    }

    /// The next word of `simple`, unless it is the number of a redirected
    /// stream or the head of a `case`.
    fn argument(&mut self, simple: &mut Simple, around: &mut Around) -> Option<()> {
        let word = self.word()?;
        let bare = !word.quoted;
        if bare
            && word.text.bytes().all(|byte| byte.is_ascii_digit())
            && matches!(self.peek(), Some('<' | '>'))
        {
            return Some(());
        }
        let test = bare && word.text == "[[" && simple.words.iter().all(Word::is_keyword);
        let choices = bare && word.text == "in";
        simple.words.push(word);
        if test {
            return self.condition(simple);
        }
        if let [before @ .., head, _, _] = simple.words.as_slice()
            && choices
            && head.is("case")
            && before
                .iter()
                .all(|word| word.is_keyword() || word.is("time"))
        {
            around.cases += 1;
            *simple = Simple::default();
            return self.clause(around);
        }
        Some(())
    }

    /// The pattern in front of a `case` branch, or the `esac` that ends it.
    fn clause(&mut self, around: &mut Around) -> Option<()> {
        loop {
            self.blanks();
            match self.peek()? {
                '\n' | '|' | '(' => self.at += 1,
                '#' => {
                    while self.peek()? != '\n' {
                        self.at += 1;
                    }
                }
                ')' => {
                    self.at += 1;
                    return Some(());
                }
                ';' | '&' | '<' | '>' => return None,
                _ => {
                    let word = self.word()?;
                    if word.is("esac") {
                        around.cases = around.cases.saturating_sub(1);
                        return Some(());
                    }
                }
            }
        }
    }

    /// The feed of a command that begins here and gets nothing.
    fn nothing(&self) -> Range<usize> {
        self.commands.len()..self.commands.len()
    }

    /// Ends the current simple command.
    fn finish(&mut self, simple: &mut Simple, around: &mut Around) {
        let mut simple = std::mem::take(simple);
        let mut first = 0;
        while let Some(word) = simple.words.get(first).filter(|word| !word.quoted) {
            match word.text.as_str() {
                "esac" => around.cases = around.cases.saturating_sub(1),
                "for" | "select" => {
                    around.groups.push(around.feed.clone());
                    first = simple.words.len();
                }
                "{" | "if" | "while" | "until" => around.groups.push(around.feed.clone()),
                "}" | "fi" | "done" => {
                    let group = around.groups.pop().map(|feed| feed.start);
                    around.closed = group.or(around.closed);
                }
                "function" => first += 1,
                // Any command may follow. With options it is the program `time`.
                "time" => match simple.words.get(first + 1).map(|word| word.text.as_str()) {
                    Some("-p") => first += 1,
                    Some(option) if option.starts_with('-') => break,
                    _ => {}
                },
                "coproc" => {
                    let named = simple.words.get(first + 2).is_some_and(|word| {
                        !word.quoted && COMPOUNDS.contains(&word.text.as_str())
                    });
                    first += usize::from(named);
                }
                keyword if KEYWORDS.contains(&keyword) => {}
                _ => break,
            }
            first += 1;
        }
        simple.words.drain(..first.min(simple.words.len()));
        if let Some(start) = around.closed.take() {
            // What follows `}` or `)` belongs to the whole group.
            around.feed = start..self.commands.len();
        }
        simple.upstream = around.feed.clone();
        simple.within = around.before..self.commands.len();
        around.before = self.commands.len() + 1;
        for heredoc in &mut self.heredocs {
            heredoc.owner.get_or_insert(self.commands.len());
        }
        self.commands.push(simple);
    }

    /// `[[ ... ]]`, where `<`, `(` and `&&` are operators of the test.
    fn condition(&mut self, simple: &mut Simple) -> Option<()> {
        loop {
            self.blanks();
            if matches!(self.peek()?, '(' | ')' | '<' | '>' | '|' | '&' | '\n' | ';') {
                self.at += 1;
                continue;
            }
            let word = self.word()?;
            let end = word.is("]]");
            simple.words.push(word);
            if end {
                return Some(());
            }
        }
    }

    fn word(&mut self) -> Option<Word> {
        let mut word = Word::default();
        while let Some(next) = self.peek() {
            match next {
                ' ' | '\t' | '\n' | ';' | '&' | '|' | ')' => break,
                '<' | '>' if self.after(1) == Some('(') => {
                    self.at += 2;
                    let first = self.commands.len();
                    self.list(Some(')'), None)?;
                    for inner in &mut self.commands[first..] {
                        inner.tapped |= next == '>';
                    }
                    word.fed = true;
                    word.expands = true;
                    word.text.push_str("<()");
                }
                '<' | '>' => break,
                '(' if word.text.ends_with('=') => {
                    // An array: its elements are read like a command, so a
                    // command stored in one is seen too.
                    self.at += 1;
                    self.list(Some(')'), None)?;
                    word.expands = true;
                }
                '(' => break,
                '\\' => {
                    // Joining two lines quotes nothing: `do\` stays a keyword.
                    let escaped = self.after(1)?;
                    if escaped != '\n' {
                        word.text.push(escaped);
                        word.quoted = true;
                    }
                    self.at += 2;
                }
                '\'' => {
                    self.at += 1;
                    word.quoted = true;
                    loop {
                        let inner = self.peek()?;
                        self.at += 1;
                        if inner == '\'' {
                            break;
                        }
                        word.text.push(inner);
                    }
                }
                '"' => {
                    self.at += 1;
                    word.quoted = true;
                    self.quoted(&mut word, Some('"'))?;
                }
                '$' => self.dollar(&mut word, false)?,
                '`' => self.backticks(&mut word)?,
                other => {
                    word.pattern |= matches!(other, '*' | '?' | '[' | '{');
                    word.text.push(other);
                    self.at += 1;
                }
            }
        }
        Some(word)
    }

    /// Text in which only `\`, `$` and backticks mean something: a double-quoted
    /// string up to `end`, or a heredoc body up to the end.
    fn quoted(&mut self, word: &mut Word, end: Option<char>) -> Option<()> {
        loop {
            let next = self.peek();
            if next == end {
                self.at += 1;
                return Some(());
            }
            match next? {
                '\\' => {
                    match self.after(1) {
                        Some('\n') => {}
                        Some(escaped @ ('$' | '`' | '"' | '\\')) => word.text.push(escaped),
                        Some(other) => word.text.extend(['\\', other]),
                        None => word.text.push('\\'),
                    }
                    self.at += 2;
                }
                '$' => self.dollar(word, true)?,
                '`' => self.backticks(word)?,
                other => {
                    word.text.push(other);
                    self.at += 1;
                }
            }
        }
    }

    fn dollar(&mut self, word: &mut Word, quoted: bool) -> Option<()> {
        self.deeper(|reader| reader.expansion(word, quoted))
    }

    fn expansion(&mut self, word: &mut Word, quoted: bool) -> Option<()> {
        self.at += 1;
        match self.peek() {
            Some('(') if self.after(1) == Some('(') => {
                self.at += 2;
                word.expands = true;
                self.arithmetic(word)?;
            }
            Some('(') => {
                self.at += 1;
                self.list(Some(')'), None)?;
                word.expands = true;
                word.text.push_str("$()");
            }
            Some('{') => {
                self.at += 1;
                word.expands = true;
                word.text.push_str("${");
                self.parameter(word, quoted)?;
            }
            Some('\'') if !quoted => {
                self.at += 1;
                word.quoted = true;
                self.escaped(word)?;
            }
            Some('"') if !quoted => {
                self.at += 1;
                word.quoted = true;
                self.quoted(word, Some('"'))?;
            }
            Some(name) if name.is_ascii_alphabetic() || name == '_' => {
                word.expands = true;
                word.text.push('$');
                while let Some(next) = self.peek() {
                    if !next.is_ascii_alphanumeric() && next != '_' {
                        break;
                    }
                    word.text.push(next);
                    self.at += 1;
                }
            }
            Some(special) if "?!#@*$-0123456789".contains(special) => {
                word.expands = true;
                word.text.extend(['$', special]);
                self.at += 1;
            }
            _ => word.text.push('$'),
        }
        Some(())
    }

    /// The rest of `${...}`.
    fn parameter(&mut self, word: &mut Word, quoted: bool) -> Option<()> {
        loop {
            match self.peek()? {
                '}' => {
                    self.at += 1;
                    word.text.push('}');
                    return Some(());
                }
                '\\' => {
                    word.text.push(self.after(1)?);
                    self.at += 2;
                }
                '"' => {
                    self.at += 1;
                    self.quoted(word, Some('"'))?;
                }
                '\'' if !quoted => {
                    self.at += 1;
                    while self.peek()? != '\'' {
                        self.at += 1;
                    }
                    self.at += 1;
                }
                '$' => self.dollar(word, quoted)?,
                '`' => self.backticks(word)?,
                other => {
                    word.text.push(other);
                    self.at += 1;
                }
            }
        }
    }

    /// The rest of `$'...'`. Codes that spell characters are refused: nobody
    /// writes them to be read.
    fn escaped(&mut self, word: &mut Word) -> Option<()> {
        loop {
            let next = self.peek()?;
            self.at += 1;
            match next {
                '\'' => return Some(()),
                '\\' => {
                    word.text.push(match self.peek()? {
                        'n' => '\n',
                        't' => '\t',
                        plain @ ('\\' | '\'' | '"') => plain,
                        _ => return None,
                    });
                    self.at += 1;
                }
                other => word.text.push(other),
            }
        }
    }

    /// The rest of `((...))`. Commands inside it are still read.
    fn arithmetic(&mut self, word: &mut Word) -> Option<()> {
        let mut open = 2_usize;
        loop {
            match self.peek()? {
                '$' => {
                    self.dollar(word, false)?;
                    continue;
                }
                '`' => {
                    self.backticks(word)?;
                    continue;
                }
                '(' => open += 1,
                // `$((a) | b)` is a command after all; bash would guess too.
                ')' if open == 2 && self.after(1) != Some(')') => return None,
                ')' if open == 2 => {
                    self.at += 2;
                    return Some(());
                }
                ')' => open -= 1,
                _ => {}
            }
            self.at += 1;
        }
    }

    fn backticks(&mut self, word: &mut Word) -> Option<()> {
        self.at += 1;
        let mut text = String::new();
        loop {
            let next = self.peek()?;
            self.at += 1;
            match next {
                '`' => break,
                '\\' => {
                    let escaped = self.peek()?;
                    self.at += 1;
                    if !matches!(escaped, '`' | '\\' | '$') {
                        text.push('\\');
                    }
                    text.push(escaped);
                }
                other => text.push(other),
            }
        }
        let mut inner = Self::new(&text, self.depth);
        inner.list(None, None)?;
        self.adopt(inner);
        word.expands = true;
        word.text.push_str("$()");
        Some(())
    }

    /// Takes over the commands that a reader of nested text found.
    fn adopt(&mut self, inner: Self) {
        let offset = self.commands.len();
        self.commands
            .extend(inner.commands.into_iter().map(|mut simple| {
                for range in [&mut simple.upstream, &mut simple.within] {
                    *range = range.start + offset..range.end + offset;
                }
                simple
            }));
    }

    fn redirect(&mut self, simple: &mut Simple) -> Option<()> {
        if self.eat('>') {
            let _ = self.eat('>') || self.eat('|');
            let stream = self.eat('&');
            let target = self.target()?;
            let number = target
                .text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-');
            if !(stream && number) {
                simple.writes.push(target);
            }
            return Some(());
        }
        self.at += 1;
        if !self.eat('<') {
            if self.eat('&') {
                self.target()?;
            } else if self.eat('>') {
                let target = self.target()?;
                simple.writes.push(target);
            } else {
                let target = self.target()?;
                simple.reads.push(target);
            }
        } else if self.eat('<') {
            let target = self.target()?;
            simple.input.push(target);
        } else {
            let tabs = self.eat('-');
            let target = self.target()?;
            self.heredocs.push(Heredoc {
                expands: !target.quoted,
                delimiter: target.text,
                tabs,
                owner: None,
            });
        }
        Some(())
    }

    fn target(&mut self) -> Option<Word> {
        self.blanks();
        let word = self.word()?;
        (word.quoted || !word.text.is_empty()).then_some(word)
    }

    /// The bodies of the heredocs announced on the line that just ended.
    fn heredoc_bodies(&mut self) -> Option<()> {
        for heredoc in std::mem::take(&mut self.heredocs) {
            let mut body = String::new();
            loop {
                if self.at >= self.chars.len() {
                    return None;
                }
                let rest = &self.chars[self.at..];
                let length = rest
                    .iter()
                    .position(|character| *character == '\n')
                    .unwrap_or(rest.len());
                let mut line: String = rest[..length].iter().collect();
                self.at += length + 1;
                // The shell joins such lines before it looks for the delimiter.
                while heredoc.expands && is_continued(&line) {
                    line.pop();
                    let rest = self.chars.get(self.at..).filter(|rest| !rest.is_empty())?;
                    let more = rest.iter().take_while(|character| **character != '\n');
                    let before = line.len();
                    line.extend(more);
                    self.at += line[before..].chars().count() + 1;
                }
                let line = if heredoc.tabs {
                    line.trim_start_matches('\t')
                } else {
                    line.as_str()
                };
                if line == heredoc.delimiter {
                    // The line feed after the delimiter also ends a command.
                    self.at = (self.at - 1).min(self.chars.len());
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
            let mut shown = Word::default();
            if heredoc.expands {
                let mut inner = Self::new(&body, self.depth);
                inner.quoted(&mut shown, None)?;
                self.adopt(inner);
            }
            // As written, because a shell that gets it reads it once more.
            shown.text = body;
            if let Some(owner) = heredoc.owner.and_then(|owner| self.commands.get_mut(owner)) {
                owner.input.push(shown);
            }
        }
        Some(())
    }
}
