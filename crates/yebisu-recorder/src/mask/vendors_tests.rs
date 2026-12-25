//! Every prefix of the table, in everything that is made of the table.

use super::*;
use crate::mask::{rules::Rules, t1, tests::rules};

/// `length` characters that a token of this kind goes on with.
fn rest(vendor: &Vendor, length: usize) -> String {
    let letters = match vendor.rest {
        "0-9a-f" | "0-9a-f-" | "0-9A-Fa-f" => "0a1b2c3d4e5f60718293",
        "0-9A-Z" => "Q7ZT3LW9XK2VB8NM4RF6",
        _ => "q7Zt3Lw9Xk2Vb8Nm4Rf6",
    };
    letters.chars().cycle().take(length).collect()
}

fn found(rules: &Rules, line: &str) -> Vec<String> {
    let spans = rules.spans_of(line).into_iter();
    spans.map(|span| line[span.range].to_owned()).collect()
}

#[test]
fn every_prefix_is_known_everywhere() {
    let rules = rules();
    for vendor in VENDORS {
        let token = format!("{}{}", vendor.prefix, rest(vendor, vendor.least));
        for line in [
            format!("using {token} now"),
            format!("鍵は{token}です"),
            format!("「{token}」"),
            token.clone(),
        ] {
            assert_eq!(found(&rules, &line), [token.as_str()], "{line}");
        }
        assert!(t1::public_prefix(&token) >= vendor.prefix.len(), "{token}");
        // Cut off by a narrow column.
        if vendor.cut > 0 {
            let cut = format!("{}{}", vendor.prefix, rest(vendor, vendor.cut + 2));
            assert_eq!(
                found(&rules, &format!("│ {cut}… │")),
                [cut.as_str()],
                "{cut}"
            );
        }
        // Not finished: it waits.
        let start = format!("{}{}", vendor.prefix, rest(vendor, 5));
        let open = rules.unfinished(&format!("key {start}"), false);
        assert!(open.is_some_and(|(_, is_secret)| is_secret), "{start}");
    }
}

#[test]
fn names_that_begin_like_a_token_stay() {
    let rules = rules();
    for line in [
        "npm_config_registry hf_hub_download sk-learn sk-folding",
        "monkey-1f00 secret_key_base key-value",
        "xai-org pul-request dapi_client cioran",
        "the SG. and sl. are short",
        "nfc_reader_open nfp_none",
        "glc_context jina_embeddings",
    ] {
        assert_eq!(found(&rules, line), Vec::<String>::new(), "{line}");
        for word in line.split(' ') {
            assert_eq!(rules.unfinished(word, false), None, "{word}");
        }
    }
}

#[test]
fn a_token_with_two_dots_is_found_without_a_prefix() {
    let rules = rules();
    // Made up: a number in base64, a time, a signature.
    let number = crate::mask::scenarios::base64(b"481516234200112358");
    let token = [&number, "Xk2Vb8", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5P"].join(".");
    assert_eq!(found(&rules, &format!("bot {token} up")), [token]);
    for line in [
        "docs.python.org/3.library.html",
        "1.2.3.4.5.6.7",
        "a.b.c......",
    ] {
        assert_eq!(found(&rules, line), Vec::<String>::new(), "{line}");
    }
}
