//! Code colours for a diff: the keywords, strings, numbers and comments of
//! common languages, chosen by the file's name. It reads one line at a time
//! and remembers nothing, so a diff's missing lines cannot mislead it; the
//! middle of a long comment or string is drawn as plain code.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Comment,
    Keyword,
    Number,
    String,
}

#[derive(Debug)]
pub(crate) struct Language {
    /// File name endings after the last dot, or whole names without one.
    files: &'static [&'static str],
    /// What starts a comment that runs to the end of the line.
    comments: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    /// `'` encloses one character; alone it is a lifetime or a digit mark.
    characters: bool,
    /// Keywords count in any case.
    any_case: bool,
    keywords: &'static [&'static str],
}

const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));

static PLAIN: Language = Language {
    files: &[],
    comments: &[],
    block: None,
    quotes: &[],
    characters: false,
    any_case: false,
    keywords: &[],
};

static LANGUAGES: &[Language] = &[
    Language {
        files: &["rs"],
        comments: &["//"],
        block: C_BLOCK,
        quotes: &['"'],
        characters: true,
        any_case: false,
        keywords: &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
            "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
            "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while",
        ],
    },
    Language {
        files: &[
            "cjs", "cts", "js", "jsx", "mjs", "mts", "svelte", "ts", "tsx", "vue",
        ],
        comments: &["//"],
        block: C_BLOCK,
        quotes: &['"', '\'', '`'],
        characters: false,
        any_case: false,
        keywords: &[
            "abstract",
            "any",
            "as",
            "async",
            "await",
            "boolean",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "declare",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "keyof",
            "let",
            "namespace",
            "new",
            "null",
            "number",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "return",
            "satisfies",
            "static",
            "string",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
        ],
    },
    Language {
        files: &[
            "c", "cc", "cpp", "cs", "cxx", "dart", "go", "h", "hpp", "java", "kt", "kts", "m",
            "mm", "php", "scala", "swift", "zig",
        ],
        comments: &["//"],
        block: C_BLOCK,
        quotes: &['"'],
        characters: true,
        any_case: false,
        keywords: &[
            "abstract",
            "async",
            "auto",
            "await",
            "bool",
            "boolean",
            "break",
            "byte",
            "case",
            "catch",
            "chan",
            "char",
            "class",
            "const",
            "continue",
            "data",
            "default",
            "defer",
            "do",
            "double",
            "else",
            "enum",
            "export",
            "extends",
            "extension",
            "extern",
            "false",
            "final",
            "finally",
            "float",
            "for",
            "foreach",
            "func",
            "fun",
            "function",
            "go",
            "guard",
            "if",
            "implements",
            "import",
            "in",
            "include",
            "init",
            "inline",
            "int",
            "interface",
            "internal",
            "let",
            "long",
            "map",
            "namespace",
            "new",
            "nil",
            "null",
            "nullptr",
            "object",
            "override",
            "package",
            "private",
            "protected",
            "protocol",
            "pub",
            "public",
            "range",
            "return",
            "self",
            "short",
            "signed",
            "sizeof",
            "static",
            "string",
            "struct",
            "super",
            "switch",
            "template",
            "this",
            "throw",
            "throws",
            "true",
            "try",
            "type",
            "typedef",
            "union",
            "unsigned",
            "using",
            "val",
            "var",
            "virtual",
            "void",
            "volatile",
            "when",
            "where",
            "while",
        ],
    },
    Language {
        files: &["py", "pyi"],
        comments: &["#"],
        block: None,
        quotes: &['"', '\''],
        characters: false,
        any_case: false,
        keywords: &[
            "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
            "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
            "if", "import", "in", "is", "lambda", "match", "nonlocal", "not", "or", "pass",
            "raise", "return", "self", "try", "while", "with", "yield",
        ],
    },
    Language {
        files: &[
            "bash",
            "cmake",
            "conf",
            "dockerfile",
            "ex",
            "exs",
            "fish",
            "gemfile",
            "gitignore",
            "ini",
            "justfile",
            "makefile",
            "mk",
            "nix",
            "pl",
            "r",
            "rakefile",
            "rb",
            "sh",
            "tf",
            "toml",
            "yaml",
            "yml",
            "zsh",
        ],
        comments: &["#"],
        block: None,
        quotes: &['"', '\''],
        characters: false,
        any_case: false,
        keywords: &[
            "ARG",
            "CMD",
            "COPY",
            "ENTRYPOINT",
            "ENV",
            "EXPOSE",
            "FROM",
            "RUN",
            "USER",
            "WORKDIR",
            "begin",
            "break",
            "case",
            "class",
            "continue",
            "def",
            "do",
            "done",
            "elif",
            "else",
            "elsif",
            "end",
            "ensure",
            "esac",
            "exit",
            "export",
            "false",
            "fi",
            "for",
            "function",
            "if",
            "in",
            "local",
            "module",
            "nil",
            "null",
            "require",
            "rescue",
            "return",
            "self",
            "set",
            "shift",
            "then",
            "true",
            "unless",
            "until",
            "while",
            "yield",
        ],
    },
    Language {
        files: &["json", "json5", "jsonc"],
        comments: &["//"],
        block: C_BLOCK,
        quotes: &['"'],
        characters: false,
        any_case: false,
        keywords: &["false", "null", "true"],
    },
    Language {
        files: &["css", "less", "scss"],
        comments: &[],
        block: C_BLOCK,
        quotes: &['"', '\''],
        characters: false,
        any_case: false,
        keywords: &["important", "import", "media", "supports", "var"],
    },
    Language {
        files: &["htm", "html", "plist", "svg", "xml"],
        comments: &[],
        block: Some(("<!--", "-->")),
        quotes: &['"'],
        characters: false,
        any_case: false,
        keywords: &[],
    },
    Language {
        files: &["hs", "lua", "sql"],
        comments: &["--"],
        block: C_BLOCK,
        quotes: &['\'', '"'],
        characters: false,
        any_case: true,
        keywords: &[
            "add",
            "alter",
            "and",
            "as",
            "begin",
            "by",
            "case",
            "column",
            "commit",
            "constraint",
            "create",
            "data",
            "default",
            "delete",
            "distinct",
            "do",
            "drop",
            "else",
            "end",
            "false",
            "for",
            "foreign",
            "from",
            "function",
            "group",
            "having",
            "if",
            "in",
            "index",
            "insert",
            "into",
            "is",
            "join",
            "key",
            "left",
            "let",
            "limit",
            "local",
            "module",
            "nil",
            "not",
            "null",
            "on",
            "or",
            "order",
            "primary",
            "references",
            "repeat",
            "return",
            "select",
            "set",
            "table",
            "then",
            "true",
            "type",
            "union",
            "unique",
            "until",
            "update",
            "values",
            "view",
            "when",
            "where",
            "while",
            "with",
        ],
    },
];

impl Language {
    pub(crate) fn of(path: &[u8]) -> &'static Self {
        let name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
        let end = name.rsplit(|byte| *byte == b'.').next().unwrap_or(name);
        LANGUAGES
            .iter()
            .find(|language| {
                language
                    .files
                    .iter()
                    .any(|file| file.as_bytes().eq_ignore_ascii_case(end))
            })
            .unwrap_or(&PLAIN)
    }

    /// The coloured parts of `line`, in order, on character boundaries.
    pub(crate) fn tokens(&self, line: &str) -> Vec<(Range<usize>, Token)> {
        let mut found = Vec::new();
        if self.files.is_empty() {
            return found;
        }
        if self.block == C_BLOCK && inside_comment(line) {
            found.push((0..line.len(), Token::Comment));
            return found;
        }
        let mut at = 0;
        let mut before = ' ';
        while let Some(c) = line[at..].chars().next() {
            let rest = &line[at..];
            let (length, token) = if let Some(length) = self.comment(rest, before) {
                (length, Some(Token::Comment))
            } else if let Some(length) = self.string(rest, c) {
                (length, Some(Token::String))
            } else if c.is_ascii_digit() {
                (number(rest), Some(Token::Number))
            } else if c == '_' || c.is_alphabetic() {
                let length = word(rest);
                let keyword = self.keyword(&rest[..length]);
                (length, keyword.then_some(Token::Keyword))
            } else {
                (c.len_utf8(), None)
            };
            if let Some(token) = token {
                found.push((at..at + length, token));
            }
            before = line[at..at + length].chars().next_back().unwrap_or(c);
            at += length;
        }
        found
    }

    fn comment(&self, rest: &str, before: char) -> Option<usize> {
        let to_the_end = self.comments.iter().any(|mark| {
            rest.starts_with(mark)
                // `#` inside a word, a URL's `//` after its colon.
                && (*mark != "#" || before.is_whitespace())
                && (*mark != "//" || before != ':')
        });
        if to_the_end {
            return Some(rest.len());
        }
        let (open, close) = self.block?;
        let inner = rest.strip_prefix(open)?;
        Some(
            inner
                .find(close)
                .map_or(rest.len(), |at| open.len() + at + close.len()),
        )
    }

    /// A string that ends on this line.
    fn string(&self, rest: &str, quote: char) -> Option<usize> {
        let character = quote == '\'' && self.characters;
        if !character && !self.quotes.contains(&quote) {
            return None;
        }
        let mut escaped = false;
        for (count, (at, c)) in rest.char_indices().skip(1).enumerate() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                let one = count == 1 || rest[1..].starts_with('\\');
                return (!character || one).then_some(at + quote.len_utf8());
            }
        }
        None
    }

    fn keyword(&self, word: &str) -> bool {
        self.keywords
            .iter()
            .any(|known| *known == word || self.any_case && known.eq_ignore_ascii_case(word))
    }
}

/// ` * text`, the usual middle and end of a block comment.
fn inside_comment(line: &str) -> bool {
    let line = line.trim_start();
    line == "*" || line.starts_with("* ") || line.starts_with("*/")
}

fn word(rest: &str) -> usize {
    rest.find(|c: char| c != '_' && !c.is_alphanumeric())
        .unwrap_or(rest.len())
}

/// Digits with their base, separators, fraction and suffix; not `1..2`.
fn number(rest: &str) -> usize {
    let end = rest
        .find(|c: char| c != '_' && c != '.' && !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    rest[..end].find("..").unwrap_or(end)
}
