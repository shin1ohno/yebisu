use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmore";

fn reading() -> Reading {
    Reading::new("/a".to_owned())
}

/// Answers the question that waits with these bytes of a file so long.
fn part(reading: &mut Reading, bytes: &[u8], total: u64) {
    let offset = reading.bytes().len() as u64;
    assert!(reading.next(1).is_some(), "nothing was asked");
    assert!(reading.is_asked(1) && !reading.is_asked(2));
    let data = STANDARD.encode(bytes);
    reading.put(&Part {
        offset,
        total,
        data: &data,
        error: "",
    });
}

#[test]
fn what_it_is_is_told_from_its_bytes() {
    for (bytes, kind) in [
        (PNG, Kind::Picture),
        (b"RIFF\x08\0\0\0WEBPVP8 ".as_slice(), Kind::Picture),
        (b"%PDF-1.7\n\xe2\xe3", Kind::Pdf),
        (b"# Title\n\ttext \x1b[1m", Kind::Text),
        ("日本".as_bytes().get(..5).unwrap_or_default(), Kind::Text),
        (b"", Kind::Text),
        (b"\x7fELF\x02\x01", Kind::Other),
        (b"a\0b", Kind::Other),
        (b"\xff\xfea\0", Kind::Other),
    ] {
        assert_eq!(Kind::of(bytes), kind, "{bytes:?}");
    }
}

#[test]
fn a_picture_is_read_to_its_end() {
    let mut reading = reading();
    part(&mut reading, PNG, 15);
    assert!(!reading.is_done());
    part(&mut reading, b"123", 15);
    assert!(reading.is_done() && reading.is_whole());
    assert_eq!(reading.bytes(), b"\x89PNG\r\n\x1a\nmore123");
    assert_eq!(reading.next(3), None);
}

#[test]
fn only_what_is_shown_is_read() {
    // A PDF and a file nobody knows wait until they are to be handed on.
    let mut reading = reading();
    part(&mut reading, b"%PDF-1.7", 20);
    assert!(reading.is_done() && !reading.is_whole());
    assert_eq!(reading.next(2), None);
    reading.want_all();
    part(&mut reading, b"0123456789ab", 20);
    assert!(reading.is_whole());

    let mut reading = self::reading();
    let text = "x".repeat(MAX_TEXT as usize);
    part(&mut reading, text.as_bytes(), MAX_FILE + 1);
    assert!(reading.is_done() && !reading.can_be_whole());
    reading.want_all();
    assert_eq!(reading.trouble(), Some(&Trouble::TooLarge(MAX_FILE + 1)));
    assert_eq!(reading.next(2), None);
}

#[test]
fn a_host_cannot_send_more_than_it_said() {
    let mut reading = reading();
    part(&mut reading, b"abcdef", 3);
    assert_eq!(reading.bytes(), b"abc");
    let mut reading = self::reading();
    part(&mut reading, b"abc", u64::MAX);
    reading.next(1);
    for (offset, total, data) in [(0, u64::MAX, "YQ=="), (3, 2, "YQ=="), (3, u64::MAX, "")] {
        let mut reading = self::reading();
        part(&mut reading, b"abc", 100);
        reading.next(1);
        reading.put(&Part {
            offset,
            total,
            data,
            error: "",
        });
        assert_eq!(
            reading.trouble(),
            Some(&Trouble::Changed),
            "{offset} {total}"
        );
        assert!(reading.bytes().is_empty());
    }
}

#[test]
fn a_log_that_grows_is_read_as_it_was() {
    let mut reading = reading();
    part(&mut reading, b"one\n", 8);
    part(&mut reading, b"two\nthree\n", 14);
    assert_eq!(reading.bytes(), b"one\ntwo\n");
    assert!(reading.is_whole());
}

#[test]
fn an_error_of_the_host_ends_it() {
    let mut reading = reading();
    reading.next(1);
    reading.put(&Part {
        offset: 0,
        total: 0,
        data: "",
        error: "Permission denied",
    });
    let said = Trouble::Host("Permission denied".to_owned());
    assert_eq!(reading.trouble(), Some(&said));
    assert_eq!(reading.next(2), None);
    // An empty file is none.
    let mut reading = self::reading();
    part(&mut reading, b"", 0);
    assert!(reading.is_whole() && reading.trouble().is_none());
}

#[test]
fn another_connection_goes_on_where_it_stopped() {
    let mut reading = reading();
    part(&mut reading, PNG, 15);
    assert!(reading.next(4).is_some());
    reading.ask_again();
    let again = reading.next(5);
    let wanted = ClientControl::Fetch {
        id: 5,
        path: "/a".to_owned(),
        offset: 12,
    };
    assert_eq!(again, Some(wanted));
}
