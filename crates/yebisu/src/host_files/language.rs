//! The language of a file, by its full name first and its extension second,
//! and how each is written, for the small lexer in `lexer.rs`. Every colour
//! is a hint: a wrong one never hides or changes text.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    Plain,
    C,
    Css,
    Dockerfile,
    Go,
    GoMod,
    Java,
    JavaScript,
    Json,
    Just,
    Kotlin,
    Make,
    Python,
    Ruby,
    Rust,
    Shell,
    Sql,
    Swift,
    Toml,
    Yaml,
}

/// Where a line's first word is a name that gets a colour of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Names {
    None,
    /// `key = value`, `key: value`.
    Before(char),
    /// A target or recipe at the start of the line, before a `:`.
    Target,
}

/// How a language is written.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rules {
    pub(super) comments: &'static [&'static str],
    /// Block comments' start and end.
    pub(super) block: Option<(&'static str, &'static str)>,
    /// Marks of a text that ends on its line.
    pub(super) quotes: &'static [char],
    /// Marks of a text that may go on over lines.
    pub(super) long_quotes: &'static [&'static str],
    pub(super) keywords: &'static [&'static str],
    /// Keywords count only as the first word, in any case (Dockerfile).
    pub(super) first_word: bool,
    pub(super) names: Names,
}

const PLAIN: Rules = Rules {
    comments: &[],
    block: None,
    quotes: &[],
    long_quotes: &[],
    keywords: &[],
    first_word: false,
    names: Names::None,
};
/// `//`, `/* */` and quotes, as in most languages.
const BRACES: Rules = Rules {
    comments: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"', '\''],
    ..PLAIN
};
/// `#` and quotes, as in most configuration files.
const HASH: Rules = Rules {
    comments: &["#"],
    quotes: &['"', '\''],
    ..PLAIN
};

impl Language {
    pub(crate) fn for_name(name: &str) -> Self {
        let name = name.rsplit('/').next().unwrap_or(name);
        match name {
            "go.mod" | "go.work" => return Self::GoMod,
            "Dockerfile" | "Containerfile" => return Self::Dockerfile,
            "justfile" | "Justfile" | ".justfile" => return Self::Just,
            "Makefile" | "makefile" | "GNUmakefile" => return Self::Make,
            "Cargo.lock" | "Pipfile" | "uv.lock" | "poetry.lock" => return Self::Toml,
            "Gemfile" | "Rakefile" | "Podfile" | "Fastfile" => return Self::Ruby,
            ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | ".zprofile" | ".zshenv"
            | ".envrc" | ".env" => return Self::Shell,
            _ => {}
        }
        if name.starts_with("Dockerfile.") || name.starts_with("Containerfile.") {
            return Self::Dockerfile;
        }
        name.rsplit_once('.')
            .map_or(Self::Plain, |(_, extension)| Self::for_tag(extension))
    }

    /// By a file's extension or the word after a code fence.
    pub(crate) fn for_tag(tag: &str) -> Self {
        match tag.to_ascii_lowercase().as_str() {
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" | "cs" | "c++" => Self::C,
            "css" | "scss" | "less" => Self::Css,
            "dockerfile" | "docker" => Self::Dockerfile,
            "go" | "golang" => Self::Go,
            "gomod" | "gowork" => Self::GoMod,
            "java" | "gradle" | "groovy" | "scala" => Self::Java,
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "javascript" | "typescript" => {
                Self::JavaScript
            }
            "json" | "jsonc" | "json5" | "jsonl" | "webmanifest" => Self::Json,
            "just" | "justfile" => Self::Just,
            "kt" | "kts" | "kotlin" => Self::Kotlin,
            "make" | "mk" | "makefile" => Self::Make,
            "py" | "pyi" | "python" | "bzl" | "star" => Self::Python,
            "rb" | "ruby" | "gemspec" | "podspec" => Self::Ruby,
            "rs" | "rust" => Self::Rust,
            "sh" | "bash" | "zsh" | "fish" | "shell" | "ksh" | "command" => Self::Shell,
            "sql" => Self::Sql,
            "swift" => Self::Swift,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            _ => Self::Plain,
        }
    }

    pub(super) fn rules(self) -> Rules {
        match self {
            Self::Plain => PLAIN,
            Self::C => Rules {
                keywords: &[
                    "auto",
                    "bool",
                    "break",
                    "case",
                    "char",
                    "class",
                    "const",
                    "constexpr",
                    "continue",
                    "default",
                    "delete",
                    "do",
                    "double",
                    "else",
                    "enum",
                    "extern",
                    "false",
                    "float",
                    "for",
                    "if",
                    "include",
                    "define",
                    "endif",
                    "ifdef",
                    "ifndef",
                    "int",
                    "long",
                    "namespace",
                    "new",
                    "nullptr",
                    "private",
                    "protected",
                    "public",
                    "return",
                    "short",
                    "signed",
                    "sizeof",
                    "static",
                    "struct",
                    "switch",
                    "template",
                    "this",
                    "true",
                    "typedef",
                    "typename",
                    "union",
                    "unsigned",
                    "using",
                    "var",
                    "virtual",
                    "void",
                    "volatile",
                    "while",
                ],
                ..BRACES
            },
            Self::Css => Rules {
                comments: &[],
                names: Names::Before(':'),
                ..BRACES
            },
            Self::Dockerfile => Rules {
                keywords: &[
                    "add",
                    "arg",
                    "cmd",
                    "copy",
                    "entrypoint",
                    "env",
                    "expose",
                    "from",
                    "healthcheck",
                    "label",
                    "maintainer",
                    "onbuild",
                    "run",
                    "shell",
                    "stopsignal",
                    "user",
                    "volume",
                    "workdir",
                ],
                first_word: true,
                ..HASH
            },
            Self::Go => Rules {
                long_quotes: &["`"],
                keywords: &[
                    "break",
                    "case",
                    "chan",
                    "const",
                    "continue",
                    "default",
                    "defer",
                    "else",
                    "fallthrough",
                    "false",
                    "for",
                    "func",
                    "go",
                    "goto",
                    "if",
                    "import",
                    "interface",
                    "map",
                    "nil",
                    "package",
                    "range",
                    "return",
                    "select",
                    "struct",
                    "switch",
                    "true",
                    "type",
                    "var",
                ],
                ..BRACES
            },
            Self::GoMod => Rules {
                block: None,
                quotes: &['"', '`'],
                keywords: &[
                    "exclude",
                    "go",
                    "godebug",
                    "ignore",
                    "module",
                    "replace",
                    "require",
                    "retract",
                    "tool",
                    "toolchain",
                    "use",
                ],
                first_word: true,
                ..BRACES
            },
            Self::Java => Rules {
                long_quotes: &["\"\"\""],
                keywords: &[
                    "abstract",
                    "boolean",
                    "break",
                    "case",
                    "catch",
                    "class",
                    "continue",
                    "def",
                    "default",
                    "do",
                    "double",
                    "else",
                    "enum",
                    "extends",
                    "false",
                    "final",
                    "finally",
                    "float",
                    "for",
                    "if",
                    "implements",
                    "import",
                    "instanceof",
                    "int",
                    "interface",
                    "long",
                    "new",
                    "null",
                    "object",
                    "package",
                    "private",
                    "protected",
                    "public",
                    "record",
                    "return",
                    "static",
                    "super",
                    "switch",
                    "this",
                    "throw",
                    "throws",
                    "trait",
                    "true",
                    "try",
                    "val",
                    "var",
                    "void",
                    "while",
                ],
                ..BRACES
            },
            Self::JavaScript => Rules {
                long_quotes: &["`"],
                keywords: &[
                    "as",
                    "async",
                    "await",
                    "break",
                    "case",
                    "catch",
                    "class",
                    "const",
                    "continue",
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
                    "let",
                    "new",
                    "null",
                    "of",
                    "readonly",
                    "return",
                    "static",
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
                ..BRACES
            },
            Self::Json => Rules {
                quotes: &['"'],
                keywords: &["false", "null", "true"],
                names: Names::Before(':'),
                ..BRACES
            },
            Self::Just => Rules {
                keywords: &[
                    "alias", "else", "export", "false", "if", "import", "mod", "set", "true",
                ],
                names: Names::Target,
                ..HASH
            },
            Self::Kotlin => Rules {
                long_quotes: &["\"\"\""],
                keywords: &[
                    "as",
                    "break",
                    "by",
                    "class",
                    "companion",
                    "continue",
                    "data",
                    "do",
                    "else",
                    "enum",
                    "false",
                    "for",
                    "fun",
                    "if",
                    "import",
                    "in",
                    "interface",
                    "internal",
                    "is",
                    "lateinit",
                    "null",
                    "object",
                    "open",
                    "override",
                    "package",
                    "private",
                    "protected",
                    "public",
                    "return",
                    "sealed",
                    "super",
                    "suspend",
                    "this",
                    "throw",
                    "true",
                    "try",
                    "val",
                    "var",
                    "when",
                    "while",
                ],
                ..BRACES
            },
            Self::Make => Rules {
                keywords: &[
                    "define", "else", "endef", "endif", "export", "ifdef", "ifeq", "ifndef",
                    "ifneq", "include", "override", "undefine", "unexport", "vpath",
                ],
                first_word: true,
                names: Names::Target,
                ..HASH
            },
            Self::Python => Rules {
                long_quotes: &["\"\"\"", "'''"],
                keywords: &[
                    "False", "None", "True", "and", "as", "assert", "async", "await", "break",
                    "class", "continue", "def", "del", "elif", "else", "except", "finally", "for",
                    "from", "global", "if", "import", "in", "is", "lambda", "match", "nonlocal",
                    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
                ],
                ..HASH
            },
            Self::Ruby => Rules {
                keywords: &[
                    "alias", "and", "begin", "break", "case", "class", "def", "do", "else",
                    "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil",
                    "not", "or", "require", "rescue", "return", "self", "super", "then", "true",
                    "unless", "until", "when", "while", "yield",
                ],
                ..HASH
            },
            Self::Rust => Rules {
                keywords: &[
                    "Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn",
                    "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let",
                    "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self",
                    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
                    "while",
                ],
                ..BRACES
            },
            Self::Shell => Rules {
                keywords: &[
                    "case", "do", "done", "elif", "else", "esac", "eval", "exec", "exit", "export",
                    "fi", "for", "function", "if", "in", "local", "readonly", "return", "set",
                    "shift", "source", "then", "trap", "unset", "until", "while",
                ],
                ..HASH
            },
            Self::Sql => Rules {
                comments: &["--"],
                keywords: &[
                    "ALTER", "AND", "AS", "BY", "CREATE", "DELETE", "DROP", "FROM", "GROUP",
                    "INDEX", "INSERT", "INTO", "JOIN", "LEFT", "LIMIT", "NOT", "NULL", "ON", "OR",
                    "ORDER", "PRIMARY", "SELECT", "SET", "TABLE", "UPDATE", "VALUES", "WHERE",
                    "alter", "and", "as", "by", "create", "delete", "drop", "from", "group",
                    "index", "insert", "into", "join", "left", "limit", "not", "null", "on", "or",
                    "order", "primary", "select", "set", "table", "update", "values", "where",
                ],
                ..BRACES
            },
            Self::Swift => Rules {
                long_quotes: &["\"\"\""],
                keywords: &[
                    "actor",
                    "as",
                    "async",
                    "await",
                    "break",
                    "case",
                    "catch",
                    "class",
                    "continue",
                    "default",
                    "defer",
                    "do",
                    "else",
                    "enum",
                    "extension",
                    "false",
                    "for",
                    "func",
                    "guard",
                    "if",
                    "import",
                    "in",
                    "init",
                    "is",
                    "let",
                    "nil",
                    "private",
                    "protocol",
                    "public",
                    "return",
                    "self",
                    "static",
                    "struct",
                    "super",
                    "switch",
                    "throw",
                    "throws",
                    "true",
                    "try",
                    "var",
                    "where",
                    "while",
                ],
                ..BRACES
            },
            Self::Toml => Rules {
                long_quotes: &["\"\"\"", "'''"],
                keywords: &["false", "true"],
                names: Names::Before('='),
                ..HASH
            },
            Self::Yaml => Rules {
                keywords: &["false", "no", "null", "off", "on", "true", "yes"],
                names: Names::Before(':'),
                ..HASH
            },
        }
    }
}

#[cfg(test)]
#[path = "language_tests.rs"]
mod tests;
