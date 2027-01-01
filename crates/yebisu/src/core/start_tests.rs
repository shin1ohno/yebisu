use super::*;

#[test]
fn a_typed_command_reads_as_its_words() {
    let read = |line: &str| words(line).map(|words| words.join("|"));
    assert_eq!(read("  pi  --model x "), Some("pi|--model|x".into()));
    assert_eq!(
        read(r#"nvim 'my notes.md' "a b"c"#),
        Some("nvim|my notes.md|a bc".into())
    );
    assert_eq!(read(r#"a\ b "" '\n'"#), Some(r"a b||\n".into()));
    assert_eq!(
        read("$(x) ; y"),
        Some("$(x)|;|y".into()),
        "no shell reads it"
    );
    assert_eq!(read("a 'b"), None);
    assert_eq!(read("a \\"), None);
    assert_eq!(read(""), Some(String::new()));
    for argv in [
        vec!["pi".to_owned()],
        vec![
            "a b".into(),
            "it's".into(),
            String::new(),
            "日本 語".into(),
            r"\".into(),
        ],
    ] {
        assert_eq!(words(&line(&argv)), Some(argv));
    }
}
