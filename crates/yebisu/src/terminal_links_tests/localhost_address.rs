use super::*;

fn port(url: &str) -> Option<u16> {
    loopback(url).map(|found| found.port.get())
}

#[test]
fn only_an_address_of_the_machine_itself_is_loopback() {
    for (url, expected) in [
        ("http://localhost:5173/dashboard?x=1#top", 5173),
        ("https://LocalHost.:8443", 8443),
        ("http://app.localhost:3000/", 3000),
        ("http://127.0.0.1/x", 80),
        ("https://127.8.0.1?a:b@c", 443),
        ("http://0.0.0.0:8000/", 8000),
        ("http://[::1]:9000/a:1", 9000),
        ("http://[::1]/", 80),
        ("http://user:pw@localhost:81/", 81),
    ] {
        assert_eq!(port(url), Some(expected), "{url}");
    }
    for url in [
        "https://example.com:3000/localhost:5173",
        "http://localhost.example.com:3000/",
        "http://notlocalhost:3000/",
        "http://localhost@example.com:3000/",
        "http://192.168.0.2:3000/",
        "http://localhost:0/",
        "http://localhost:70000/",
    ] {
        assert_eq!(port(url), None, "{url}");
    }
}

/// A browser reads these as 127.0.0.1 or 0.0.0.0, which on the iPad is the
/// iPad and the forwards of every other host.
#[test]
fn an_address_a_browser_reads_as_the_machine_itself_is_loopback_too() {
    for host in [
        "127.1",
        "127.0.1",
        "0",
        "0x7f.1",
        "0X7F000001",
        "2130706433",
        "0177.0.0.01",
        "127.0.0.1.",
        "[::ffff:127.0.0.1]",
        "[::ffff:0:0]",
        "%6cocalhost",
        "127%2e0.0.1",
        "１２７.0.0.1",
        "127。0。0。1",
        "ｌｏｃａｌｈｏｓｔ",
    ] {
        assert_eq!(port(&format!("http://{host}:3000/a")), Some(3000), "{host}");
    }
    for host in [
        "1",
        "128.1",
        "127.0.0.0.1",
        "127.0.0.256",
        "127.16777216",
        "127..1",
        "0x.example",
        "127.1.example",
        "08.1",
        "[::ffff:192.168.0.2]",
    ] {
        assert_eq!(port(&format!("http://{host}:3000/a")), None, "{host}");
    }
}

#[test]
fn the_rest_of_the_address_stays_as_shown() {
    for (url, expected) in [
        (
            "http://localhost:5173/dashboard?x=1#top",
            "http://127.0.0.1:52311/dashboard?x=1#top",
        ),
        (
            "https://localhost?t=a:b@c",
            "https://127.0.0.1:52311?t=a:b@c",
        ),
        ("http://u:p@[::1]:9/x", "http://u:p@127.0.0.1:52311/x"),
    ] {
        assert_eq!(through(url, 52311).as_deref(), Some(expected));
    }
}
