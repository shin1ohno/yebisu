//! The pages behind the links that practice hosts print, served to the browser
//! on this device. Like a port forward of the app (`forwards`), it listens on
//! 127.0.0.1 only, so no other device reaches it; it exists while a session
//! needs it, and only in a build with the session.
//!
//! What the browser asks for is recorded as `Request { host: "pages" }`. No
//! request proves nothing: iPadOS may stop the app while the browser is in
//! front.
use super::shell::print;
use crate::device_check::tap;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use yebisu_check::event::Event;

/// Fixed, so a gesture can name the address it expects.
const PORT: u16 = 47156;
pub(crate) const BASE: &str = "http://127.0.0.1:47156";
/// A browser opens a few connections ahead and leaves some idle.
const AT_ONCE: usize = 8;
const PATIENCE: Duration = Duration::from_secs(5);
/// The longest head of a request.
const HEAD: u64 = 16 << 10;
/// Before the port is taken again after iPadOS took it from a sleeping app.
const REST: Duration = Duration::from_millis(500);

pub(super) struct Pages {
    stop: Arc<AtomicBool>,
    address: SocketAddr,
}

impl Pages {
    /// Listens, or says why it cannot; another app may have the port.
    pub(super) fn start() -> io::Result<Self> {
        // Tests of other checkouts run on the same machine.
        Self::listen(if cfg!(test) { 0 } else { PORT })
    }

    fn listen(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("practice-pages".into())
            .spawn(move || serve(listener, address, &stopped))?;
        Ok(Self { stop, address })
    }

    #[cfg(test)]
    fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wakes the thread, and never makes the UI thread wait. Nobody listens
        // when it has ended already.
        let address = self.address;
        let wake = move || drop(TcpStream::connect_timeout(&address, PATIENCE));
        let _ = std::thread::Builder::new()
            .name("practice-pages-end".into())
            .spawn(wake);
    }
}

fn serve(listener: TcpListener, address: SocketAddr, stop: &AtomicBool) {
    let open = Arc::new(AtomicUsize::new(0));
    let mut listener = Some(listener);
    while !stop.load(Ordering::Acquire) {
        let Some(listening) = &listener else {
            std::thread::sleep(REST);
            listener = TcpListener::bind(address).ok();
            continue;
        };
        let Ok((stream, _)) = listening.accept() else {
            listener = None;
            continue;
        };
        if stop.load(Ordering::Acquire) || open.fetch_add(1, Ordering::AcqRel) >= AT_ONCE {
            open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let done = Done(open.clone());
        let started = std::thread::Builder::new()
            .name("practice-page".into())
            .spawn(move || {
                let _done = done;
                if let Err(error) = answer(stream) {
                    tracing::debug!(%error, "a practice page was not sent");
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "practice page");
        }
    }
}

/// Counts an open connection until it ends.
struct Done(Arc<AtomicUsize>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn answer(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut head = BufReader::new(stream.try_clone()?.take(HEAD));
    let mut line = String::new();
    head.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Ok(());
    };
    // Any app on this device can connect, and say anything.
    let method = (["GET", "HEAD"].into_iter()).find(|known| *known == method);
    let (method, page) = (method.unwrap_or("other"), page(path));
    let asked = decoded(path).unwrap_or_default();
    // The rest of the head; a browser that sees its request cut off would
    // call the page broken.
    while head.read_line(&mut String::new())? > 2 {}
    // A browser asks for an icon by itself.
    if path != "/favicon.ico" {
        tap::record(|| Event::Request {
            host: "pages".to_owned(),
            method: method.to_owned(),
            // Any other path may be somebody's own text.
            target: Some(page.map_or("other", |_| asked.as_str()).to_owned()),
            args: serde_json::Map::new(),
        });
    }
    let (status, text) = match page {
        Some(kind) => ("200 OK", format!("練習用のページ「{kind}」が開きました。")),
        None => ("404 Not Found", "このページはありません。".to_owned()),
    };
    let body = format!(
        "<!doctype html><html lang=\"ja\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>practice page</title>\
         <body style=\"font: 200% system-ui; margin: 2em\"><p>{text}<p>yebisu に戻ってください。"
    );
    // Not kept, so every opening is a request.
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The kind of link that leads to `path`.
fn page(path: &str) -> Option<&'static str> {
    let path = decoded(path)?;
    let address = format!("{BASE}{path}");
    if print::long_of(address.len()).is_some_and(|link| link == address) {
        return Some("long");
    }
    ["plain", "kana", "osc8", "wide"]
        .into_iter()
        .find(|kind| print::link(kind).is_some_and(|link| link == address))
}

/// A browser writes every letter that is no ASCII as the bytes of its UTF-8.
fn decoded(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(if byte == b'%' {
            let digits = [rest.next()?, rest.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
