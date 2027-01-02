//! What a browser gets, and what is recorded of it.
use super::super::tests::requests;
use super::*;
use crate::device_check::tap::{Tape, tests::turn};

fn get(address: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap_or_else(|e| panic!("{e}"));
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: x\r\nAccept: */*\r\n\r\n"
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut text = String::new();
    stream
        .read_to_string(&mut text)
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    text
}

fn path(kind: &str) -> String {
    let link = print::link(kind).unwrap_or_default();
    link.strip_prefix(BASE).unwrap_or_default().to_owned()
}

#[test]
fn each_link_has_a_page_and_each_opening_is_a_request() {
    let _turn = turn();
    let tape = Tape::start();
    let pages = Pages::start().unwrap_or_else(|e| panic!("{e}"));
    assert!(pages.address().ip().is_loopback());
    for kind in ["plain", "osc8", "wide", "long", "plain"] {
        let text = get(pages.address(), &path(kind));
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
        assert!(text.contains(&format!("「{kind}」")), "{text}");
    }
    // The browser's own wish is no opening, and any other path is not kept.
    assert!(get(pages.address(), "/favicon.ico").starts_with("HTTP/1.1 404"));
    assert!(get(pages.address(), "/secret-host").starts_with("HTTP/1.1 404"));
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    let (plain, osc8, wide, long) = (path("plain"), path("osc8"), path("wide"), path("long"));
    assert_eq!(
        requests(&events, "pages"),
        [&plain, &osc8, &wide, &long, &plain, "other"].map(|path| ("GET", path)),
    );
}

/// Any app on the device can connect, and what it says may be somebody's text.
#[test]
fn only_what_a_browser_asks_is_written_down() {
    let _turn = turn();
    let tape = Tape::start();
    let pages = Pages::start().unwrap_or_else(|e| panic!("{e}"));
    let mut stream = TcpStream::connect(pages.address()).unwrap_or_else(|e| panic!("{e}"));
    write!(stream, "my-own-host is here\r\n\r\n").unwrap_or_else(|e| panic!("{e}"));
    let mut answer = String::new();
    let read = stream.read_to_string(&mut answer);
    assert!(
        read.is_ok() && answer.starts_with("HTTP/1.1 404"),
        "{answer}"
    );
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    assert_eq!(requests(&events, "pages"), [("other", "other")]);
}

#[test]
fn an_idle_browser_connection_holds_nobody_up_and_the_end_closes_the_port() {
    let _turn = turn();
    let pages = Pages::start().unwrap_or_else(|e| panic!("{e}"));
    let address = pages.address();
    let idle: Vec<TcpStream> = (0..AT_ONCE - 1)
        .map(|_| TcpStream::connect(address).unwrap_or_else(|e| panic!("{e}")))
        .collect();
    assert!(get(address, &path("osc8")).contains("200 OK"));
    drop((idle, pages));
    // The thread ends with its listener soon after.
    let limit = std::time::Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(address).is_ok() {
        assert!(std::time::Instant::now() < limit, "it still listens");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A browser asks for `/かな/練習` by its bytes; the record has the path as the
/// terminal showed it, so a claim can name it.
#[test]
fn a_page_is_known_by_its_decoded_path() {
    assert_eq!(page("/%E3%81%8B%E3%81%AA/%E7%B7%B4%E7%BF%92"), Some("kana"));
    assert_eq!(page("/plain?q=1"), Some("plain"));
    for length in [150, 630] {
        let long = print::long_of(length).unwrap_or_default();
        let path = long.strip_prefix(BASE).unwrap_or_default();
        assert_eq!(page(path), Some("long"));
    }
    for other in ["/long/abc/end", "/%", "/%zz", "/%ff", "/"] {
        assert_eq!(page(other), None, "{other}");
    }
}
