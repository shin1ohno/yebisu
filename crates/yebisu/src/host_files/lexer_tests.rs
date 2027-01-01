use super::{Colour, Lexer};
use crate::host_files::language::Language;

/// The coloured parts of the last of `lines`.
fn last(language: Language, lines: &[&'static str]) -> Vec<(&'static str, Colour)> {
    let mut lexer = Lexer::new(language);
    let mut seen = Vec::new();
    for line in lines {
        let colours = lexer.line(line);
        seen = colours
            .into_iter()
            .map(|(range, colour)| (&line[range], colour))
            .collect();
    }
    seen
}

#[test]
fn issue_1049_a_go_mod_line_shows_directive_versions_and_comment() {
    use Colour::*;
    assert_eq!(
        last(
            Language::GoMod,
            &["retract [v1.0.0, v1.1.0] // broken releases"]
        ),
        [
            ("retract", Keyword),
            ("v1.0.0", Number),
            ("v1.1.0", Number),
            ("// broken releases", Comment),
        ]
    );
    assert_eq!(
        last(
            Language::GoMod,
            &["replace a.test/go/tool v1.2.3 => \"../local dir//c\""]
        ),
        [
            ("replace", Keyword),
            ("v1.2.3", Number),
            ("\"../local dir//c\"", Text),
        ]
    );
}

#[test]
fn issue_1049_configuration_files_show_their_names_and_comments() {
    use Colour::*;
    type Case = (Language, &'static str, &'static [(&'static str, Colour)]);
    let cases: [Case; 9] = [
        (
            Language::Dockerfile,
            "FROM rust:1 # no comment",
            &[("FROM", Keyword), ("1", Number)],
        ),
        (Language::Dockerfile, "# syntax", &[("# syntax", Comment)]),
        (
            Language::Just,
            "build target='x': clean # c",
            &[("build", Name), ("'x'", Text), ("# c", Comment)],
        ),
        (
            Language::Just,
            "set shell := [\"sh\"]",
            &[("set", Keyword), ("\"sh\"", Text)],
        ),
        (Language::Make, "all: a.o", &[("all", Name)]),
        (Language::Make, "CC := gcc", &[]),
        (
            Language::Toml,
            "[a.b] # t",
            &[("[a.b]", Name), ("# t", Comment)],
        ),
        (
            Language::Yaml,
            "  - image: \"x\"",
            &[("image", Name), ("\"x\"", Text)],
        ),
        (
            Language::Json,
            "  \"a\": [1, true]",
            &[("\"a\"", Name), ("1", Number), ("true", Keyword)],
        ),
    ];
    for (language, line, colours) in cases {
        assert_eq!(last(language, &[line]), colours, "{line}");
    }
}

#[test]
fn comments_and_texts_go_on_over_lines() {
    use Colour::*;
    assert_eq!(last(Language::Rust, &["/* a", "b"]), [("b", Comment)]);
    assert_eq!(
        last(Language::Rust, &["/* a", "b */ fn"]),
        [("b */", Comment), ("fn", Keyword)]
    );
    assert_eq!(
        last(Language::Python, &["x = '''a", "b''' # c"]),
        [("b'''", Text), ("# c", Comment)]
    );
    assert_eq!(
        last(Language::Rust, &["fn a<'a>(c: 'b')"]),
        [("fn", Keyword), ("'b'", Text)]
    );
}

#[test]
fn hostile_lines_keep_every_colour_on_its_text() {
    let lines = [
        "\"\\",
        "'",
        "é'é",
        "```",
        "/*/*",
        "v",
        "[",
        "- ",
        ":",
        "=",
        "\"é\\é",
        "#",
        "日本: 語",
        "0é",
    ];
    for tag in [
        "c", "css", "docker", "go", "gomod", "java", "js", "json", "just", "kt", "make", "py",
        "rb", "rs", "sh", "sql", "swift", "toml", "yaml",
    ] {
        let mut lexer = Lexer::new(Language::for_tag(tag));
        for line in lines.iter().map(|part| part.repeat(700)) {
            let mut end = 0;
            for (range, _) in lexer.line(&line) {
                assert!(
                    range.start >= end && line.get(range.clone()).is_some(),
                    "{tag}: {line:.9}"
                );
                end = range.end;
            }
        }
    }
}
