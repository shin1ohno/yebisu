use super::Language;

#[test]
fn issue_1049_a_files_full_name_tells_its_language_first() {
    for (name, language) in [
        ("go.mod", Language::GoMod),
        ("go.work", Language::GoMod),
        ("Dockerfile", Language::Dockerfile),
        ("Dockerfile.dev", Language::Dockerfile),
        ("justfile", Language::Just),
        ("Makefile", Language::Make),
        ("Cargo.toml", Language::Toml),
        ("/a/b/Cargo.lock", Language::Toml),
        ("main.rs", Language::Rust),
        ("song.mod", Language::Plain),
        ("notes.xyz", Language::Plain),
        ("go", Language::Plain),
        ("", Language::Plain),
    ] {
        assert_eq!(Language::for_name(name), language, "{name}");
    }
}
