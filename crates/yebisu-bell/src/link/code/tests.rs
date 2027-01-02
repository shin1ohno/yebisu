use super::*;

fn code(addresses: &[&str]) -> JoinCode {
    JoinCode {
        token: [1; 32],
        fingerprint: [2; 32],
        addresses: addresses
            .iter()
            .map(|address| (*address).to_owned())
            .collect(),
    }
}

#[test]
fn a_code_is_one_word_that_no_shell_touches() {
    let code = code(&[
        "https://100.64.1.2:7444",
        "https://[fd7a::1]:7444",
        "https://box.local:7444",
    ]);
    let text = code.encode();
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    assert!(text.bytes().all(plain) && !text.starts_with('-'), "{text}");
    assert_eq!(JoinCode::parse(&format!(" {text}\n")).unwrap(), code);
    assert!(!format!("{code:?}").contains("1, 1"), "it holds a secret");
}

#[test]
fn what_is_no_code_is_refused() {
    let many = ["https://10.0.0.1:7444"; MAX_ADDRESSES + 1];
    let odd = |address: &str| code(&[address]).encode();
    for text in [
        String::new(),
        "yb1.".to_owned(),
        "yb1.!!!".to_owned(),
        code(&[]).encode(),
        code(&many).encode(),
        odd("https://10.0.0.1"),
        odd("https://10.0.0.1:0"),
        odd("https://a b:1"),
        odd("https://x/y:1"),
        format!("yb1.{}", "A".repeat(5_000)),
        code(&["https://10.0.0.1:7444"]).encode()[4..].to_owned(),
    ] {
        assert!(matches!(JoinCode::parse(&text), Err(Error::Code)), "{text}");
    }
}
