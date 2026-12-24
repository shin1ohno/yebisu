use super::*;

fn coloured<'a>(language: &str, source: &'a str) -> Vec<(&'a str, Word)> {
    let words = words(language, source).unwrap_or_default();
    let words = words.into_iter();
    words.map(|(range, word)| (&source[range], word)).collect()
}

const TSX: &str = "export function Card({ className = '' }: ComponentProps<'article'>) {
  return <article className={`card ${className}`}>Don't, it's {n}</article>;
const n = 1;
";

#[test]
fn issue_1541_a_type_or_a_template_colours_nothing_after_it() {
    for language in ["tsx", "ts", "jsx", "TypeScript"] {
        let words = words(language, TSX).unwrap_or_default();
        let last = TSX.find("const n").unwrap_or_default();
        let after: Vec<_> = words
            .iter()
            .filter(|(range, _)| range.end > last)
            .map(|(range, word)| (&TSX[range.clone()], *word))
            .collect();
        assert_eq!(after, [("const", Word::Keyword), ("1", Word::Number)]);
        assert_eq!(words[0], (0..6, Word::Keyword));
    }
    let texts: Vec<&str> = coloured("tsx", TSX)
        .into_iter()
        .filter(|(_, word)| *word == Word::Text)
        .map(|(text, _)| text)
        .collect();
    assert_eq!(texts, ["''", "'article'", "`card ", "`"]);
    // Another language is not coloured as one that is known.
    assert_eq!(words("zzz", TSX), None);
    assert_eq!(parts("zzz", TSX), None);
}

#[test]
fn issue_1541_what_does_not_end_on_its_line_has_no_colour() {
    let template = "let a = `for\nif ${b}\n` + 'x';\nlet c;";
    let expected = [
        ("let", Word::Keyword),
        ("'x'", Word::Text),
        ("let", Word::Keyword),
    ];
    assert_eq!(coloured("ts", template), expected);
    let open = "x = \"open\nlet a = 'b\nreturn";
    let expected = [("let", Word::Keyword), ("return", Word::Keyword)];
    assert_eq!(coloured("ts", open), expected);
    let glob = "a(src/*.ts)\nlet b; // for\n/* if\n */ let c */";
    let expected = [
        ("let", Word::Keyword),
        ("// for", Word::Comment),
        ("/* if\n */", Word::Comment),
        ("let", Word::Keyword),
    ];
    assert_eq!(coloured("ts", glob), expected);
}

#[test]
fn other_languages_have_their_own_words() {
    let rust = "fn f<'a>(x: &'a str) -> char { '\\n' } // 'x'";
    let expected = [
        ("fn", Word::Keyword),
        ("'\\n'", Word::Text),
        ("// 'x'", Word::Comment),
    ];
    assert_eq!(coloured("rust", rust), expected);
    let python = "def f(): # it's\n  \"\"\"for\n  if\"\"\"\n  return 1.5, a.b['c']";
    let expected = [
        ("def", Word::Keyword),
        ("# it's", Word::Comment),
        ("return", Word::Keyword),
        ("1.5", Word::Number),
        ("'c'", Word::Text),
    ];
    assert_eq!(coloured("python", python), expected);
}

#[test]
fn the_parts_cover_any_source() {
    let signs = [
        "`", "${", "}", "'", "\"", "/*", "*/", "//", "\\", "é", "\n", "for ", "1.", "#",
    ];
    let mut seed = 3u32;
    for round in 0..3_000 {
        let mut source = String::new();
        for _ in 0..12 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            source.push_str(signs[(seed >> 16) as usize % signs.len()]);
        }
        for language in ["ts", "rust", "python", "sh", "json"] {
            let parts = parts(language, &source).unwrap_or_default();
            let mut end = 0;
            for part in parts {
                end += part.len;
                assert!(
                    part.len > 0 && source.is_char_boundary(end),
                    "{round} {source:?}"
                );
            }
            assert_eq!(end, source.len(), "{round} {language} {source:?}");
        }
    }
    for sign in signs {
        let source = sign.repeat(200_000 / sign.len());
        assert!(parts("ts", &source).is_some());
    }
}
