use super::*;

fn details() -> Details {
    Details {
        version: "0.1.1".into(),
        build: Some("49".into()),
        system: Some([26, 1, 0]),
        on_mac: false,
        herdr: Herdr::Connected {
            major: 2,
            protocol: 1,
        },
        window: (1194., 834.),
        compact: false,
        zoom_percent: 100,
    }
}

/// The title and body a server reads from `url`: split at the reserved
/// characters first, then decoded as a form value, where `+` is a space.
pub(crate) fn read(url: &str) -> (String, String) {
    let query = url
        .strip_prefix("https://github.com/shin1ohno/yebisu/issues/new?")
        .unwrap_or_else(|| panic!("another page: {url}"));
    assert!(
        url.bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'#' | b'"' | b'<' | b'>')),
        "not a plain address: {url}"
    );
    let values: Vec<_> = query
        .split('&')
        .map(|pair| {
            pair.split_once('=')
                .unwrap_or_else(|| panic!("no value: {pair}"))
        })
        .collect();
    assert_eq!(
        values.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        ["title", "body"]
    );
    (decode(values[0].1), decode(values[1].1))
}

fn decode(value: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = value.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        bytes.push(match first {
            b'%' => {
                let digits = std::str::from_utf8(&tail[..2]).unwrap_or_else(|e| panic!("{e}"));
                rest = &tail[2..];
                u8::from_str_radix(digits, 16).unwrap_or_else(|e| panic!("{e}"))
            }
            b'+' => b' ',
            other => *other,
        });
    }
    String::from_utf8(bytes).unwrap_or_else(|e| panic!("cut inside a character: {e}"))
}

#[test]
fn the_address_decodes_to_the_title_and_body_shown() {
    let text = "日本語の入力 & #42 +1 100%\n二行目: a=b?c;d/e \"q\" <x> ~\tend 🦀";
    let issue = Issue::compose(text, Some(&details()));
    assert_eq!(issue.title, "日本語の入力 & #42 +1 100%");
    assert_eq!(
        issue.body,
        format!(
            "{text}\n\n- App: yebisu 0.1.1 (build 49)\n- iPadOS: 26.1\n- Device: iPad\n\
             - Herdr: 2 (protocol 1)\n- Window: 1194 x 834, wide, zoom 100%"
        )
    );
    assert!(!issue.is_cut());
    assert_eq!(read(&issue.url()), (issue.title.clone(), issue.body));
}

#[test]
fn an_address_is_percent_encoded_byte_by_byte() {
    assert_eq!(encode("あ&#+%\n -._~"), "%E3%81%82%26%23%2B%25%0A%20-._~");
}

#[test]
fn a_long_text_is_cut_between_characters_and_copied_whole() {
    // Offsets of one byte move the cut to every place inside a character.
    for text in ["語", "a", "🦀", "é\n"] {
        for offset in ["", "a", "aa", "aaa"] {
            let text = format!("{offset}{}", text.repeat(8_000));
            let issue = Issue::compose(&text, Some(&details()));
            let url = issue.url();
            assert!(url.len() <= MAX_URL_BYTES, "{}", url.len());
            assert!(
                url.len() > MAX_URL_BYTES - 40,
                "cut too early: {}",
                url.len()
            );
            assert_eq!(read(&url), (issue.title.clone(), issue.body.clone()));
            assert!(issue.is_cut());
            let kept = issue
                .body
                .strip_suffix(&format!("{CUT_NOTE}\n\n{}", details().text()))
                .unwrap_or_else(|| panic!("the note and the details stay"));
            assert!(text.starts_with(kept));
            assert_eq!(
                issue.copy_text(),
                format!("{}\n\n{}", text.trim(), details().text())
            );
        }
    }
}

#[test]
fn a_text_that_just_fits_is_not_cut() {
    let room = MAX_URL_BYTES - address(&title(&"a".repeat(100)), "").len();
    let fits = Issue::compose(&"a".repeat(room), None);
    assert!(!fits.is_cut());
    assert_eq!(fits.url().len(), MAX_URL_BYTES);
    assert_eq!(fits.copy_text(), fits.body);
    assert!(Issue::compose(&"a".repeat(room + 1), None).is_cut());
}

#[test]
fn details_can_be_left_out() {
    let issue = Issue::compose("Only my words\n", None);
    assert_eq!(issue.body, "Only my words");
}

#[test]
fn the_title_is_the_first_line_with_text() {
    assert_eq!(title(""), "Feedback");
    assert_eq!(title("\n \n  Keys stop \nmore"), "Keys stop");
    assert_eq!(title(&"語".repeat(60)), "語".repeat(60));
    assert_eq!(title(&"語".repeat(61)), format!("{}…", "語".repeat(60)));
}

#[test]
fn details_name_the_device_and_connection_by_kind() {
    let text = Details {
        build: None,
        system: Some([26, 1, 2]),
        on_mac: true,
        herdr: Herdr::NotConnected,
        window: (320.4, 834.),
        compact: true,
        zoom_percent: 125,
        ..details()
    }
    .text();
    assert_eq!(
        text,
        "- App: yebisu 0.1.1 (build unknown)\n- iPadOS: 26.1.2\n- Device: Mac (iPad app)\n\
         - Herdr: not connected\n- Window: 320 x 834, compact, zoom 125%"
    );
}
