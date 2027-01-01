//! Texts of session records.

use crate::mask::{
    leak::Planted,
    scenarios::{ANT, GH, JWT, PEM},
    tests::rules,
};

#[test]
fn a_text_keeps_its_shape_and_loses_its_secrets() {
    let rules = rules();
    let text = format!(
        "$ cat .env\r\nTOKEN={GH}\nパスワードは「hunter2hunter2」です\n\n-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\nthe end of it is {} as before\n{ANT}\nlast line {JWT}",
        PEM.join("\n"),
        &ANT[40..],
    );
    let masked = rules.mask_text(&text);
    assert_eq!(masked.len(), text.len());
    let secrets = [
        GH,
        ANT,
        JWT,
        "hunter2hunter2",
        PEM[0],
        PEM[1],
        PEM[2],
        PEM[3],
    ];
    assert_eq!(
        Planted::new(secrets).in_bytes(masked.as_bytes(), "text"),
        Vec::new()
    );
    for kept in [
        "$ cat .env\r\nTOKEN=*",
        "\nパスワードは「*",
        "*」です\n\n",
        "\nthe end of it is *",
        "* as before\n*",
        "\nlast line *",
    ] {
        assert!(masked.contains(kept), "{kept:?} in {masked}");
    }
    // Nothing of it is remembered.
    let part = format!("part {} of it", &ANT[20..40]);
    assert_eq!(rules.mask_text(&part), part);
}

#[test]
fn a_harmless_text_is_the_same() {
    let rules = rules();
    for text in [
        "",
        "\n",
        "a\r\n\nb",
        "日本語のテキスト\n  indented | table |\n",
    ] {
        assert_eq!(rules.mask_text(text), text);
    }
}
