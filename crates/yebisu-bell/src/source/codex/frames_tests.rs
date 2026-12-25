#![allow(clippy::unwrap_used)]

use super::*;
use tokio::net::UnixListener;

/// For a machine that has no time for these tests: both ends are in here.
const PATIENCE: Duration = Duration::from_secs(30);

fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![first];
    match payload.len() {
        length @ ..126 => frame.push(u8::try_from(length).unwrap()),
        length @ ..65_536 => {
            frame.push(126);
            frame.extend(u16::try_from(length).unwrap().to_be_bytes());
        }
        length => {
            frame.push(127);
            frame.extend((length as u64).to_be_bytes());
        }
    }
    frame.extend(payload);
    frame
}

async fn hears(sent: Vec<u8>) -> Vec<Result<Frame>> {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (read, _write) = ours.into_split();
    let mut reader = Reader {
        stream: BufReader::new(read),
        partial: None,
    };
    let sending = tokio::spawn(async move {
        let (_read, mut write) = theirs.into_split();
        // The reader may leave in the middle.
        let _ = write.write_all(&sent).await;
    });
    let mut heard = Vec::new();
    loop {
        let next = reader.next().await;
        let over = next.is_err();
        heard.push(next);
        if over {
            break;
        }
    }
    drop(reader);
    sending.await.unwrap();
    heard
}

#[tokio::test]
async fn messages_of_every_length_arrive_whole() {
    let texts: Vec<Vec<u8>> = [0, 1, 125, 126, 65_535, 65_536, 300_000]
        .iter()
        .map(|length| vec![b'x'; *length])
        .collect();
    let sent = texts.iter().flat_map(|text| frame(LAST | TEXT, text));
    let heard = hears(sent.collect()).await;
    assert_eq!(heard.len(), texts.len() + 1);
    for (heard, text) in heard.iter().zip(&texts) {
        assert_eq!(heard.as_ref().unwrap(), &Frame::Message(text.clone()));
    }
    assert!(matches!(heard.last(), Some(Err(Error::Closed))));
}

#[tokio::test]
async fn parts_are_joined_and_a_ping_may_come_between_them() {
    let sent = [
        frame(TEXT, b"one "),
        frame(LAST | PING, b"are you there"),
        frame(CONTINUATION, b"two "),
        frame(LAST | PONG, b""),
        frame(LAST | CONTINUATION, b"three"),
    ];
    let heard = hears(sent.concat()).await;
    assert_eq!(
        heard[0].as_ref().unwrap(),
        &Frame::Ping(b"are you there".to_vec())
    );
    assert_eq!(
        heard[1].as_ref().unwrap(),
        &Frame::Message(b"one two three".to_vec())
    );
}

/// The message after it must be found, or one large patch would end every
/// question of this host.
#[tokio::test]
async fn a_message_that_is_too_large_is_read_past() {
    let large = vec![b'x'; MAX_PAYLOAD + 1];
    let half = vec![b'x'; MAX_PAYLOAD / 2 + 1];
    let sent = [
        frame(LAST | TEXT, &large),
        frame(LAST | TEXT, b"next"),
        frame(TEXT, &half),
        frame(CONTINUATION, &half),
        frame(LAST | CONTINUATION, b"end"),
        frame(LAST | TEXT, b"last"),
    ];
    let heard = hears(sent.concat()).await;
    let heard: Vec<_> = heard.into_iter().filter_map(Result::ok).collect();
    assert_eq!(
        heard,
        [
            Frame::TooLarge,
            Frame::Message(b"next".to_vec()),
            Frame::TooLarge,
            Frame::Message(b"last".to_vec()),
        ]
    );
}

#[tokio::test]
async fn frames_that_no_server_sends_end_the_connection() {
    let broken = [
        // A length that nothing follows, and one that nobody has.
        vec![LAST | TEXT, 5, b'x'],
        vec![
            LAST | TEXT,
            127,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
        ],
        // Compressed, masked, of no known kind.
        frame(LAST | 0x40 | TEXT, b"x"),
        vec![LAST | TEXT, MASKED | 1, 0, 0, 0, 0, b'x'],
        frame(LAST | 0x3, b""),
        // Parts out of order, a control frame in parts, a large one.
        frame(LAST | CONTINUATION, b"x"),
        [frame(TEXT, b"x"), frame(LAST | TEXT, b"x")].concat(),
        frame(PING, b""),
        frame(LAST | PING, &[0; 126]),
        frame(LAST | CLOSE, b""),
    ];
    for sent in broken {
        let heard = hears(sent.clone()).await;
        assert_eq!(heard.len(), 1, "{:?}", &sent[..2]);
        assert!(heard[0].is_err());
    }
}

/// Answers one connection with `reply` and returns what came in.
async fn answers(listener: &UnixListener, reply: &str) -> (UnixStream, String) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    // A client that has seen enough leaves in the middle of a long reply.
    if let Err(error) = stream.write_all(reply.as_bytes()).await {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
    }
    (stream, String::from_utf8(head).unwrap())
}

/// The next message of a client, which must mask it.
async fn unmasked(server: &mut UnixStream) -> Vec<u8> {
    assert_eq!(server.read_u8().await.unwrap(), LAST | TEXT);
    let length = match server.read_u8().await.unwrap() {
        255 => server.read_u64().await.unwrap(),
        length => {
            assert_ne!(length & MASKED, 0);
            u64::from(length & !MASKED)
        }
    };
    let mask = server.read_u32().await.unwrap().to_be_bytes();
    let mut bytes = vec![0; usize::try_from(length).unwrap()];
    server.read_exact(&mut bytes).await.unwrap();
    for (byte, mask) in bytes.iter_mut().zip(mask.iter().cycle()) {
        *byte ^= mask;
    }
    bytes
}

#[tokio::test]
async fn a_client_asks_for_no_extension_and_masks_what_it_sends() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let reply = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n";
    let (connected, (mut server, head)) =
        tokio::join!(connect_within(&socket, PATIENCE), answers(&listener, reply));
    let (mut reader, mut writer) = connected.unwrap();
    assert!(head.starts_with("GET / HTTP/1.1\r\n"));
    assert!(!head.to_lowercase().contains("extensions"));
    // The second is more than a socket holds, on Linux too, so it has to be read
    // while it is written.
    for text in ["short".to_owned(), "x".repeat(700_000)] {
        let (sent, bytes) = tokio::join!(writer.message(text.as_bytes()), unmasked(&mut server));
        sent.unwrap();
        assert_eq!(bytes, text.as_bytes());
    }
    server
        .write_all(&frame(LAST | TEXT, b"hello"))
        .await
        .unwrap();
    assert_eq!(
        reader.next().await.unwrap(),
        Frame::Message(b"hello".to_vec())
    );
}

#[tokio::test]
async fn whatever_is_no_websocket_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let endless = format!("HTTP/1.1 101 Yes\r\n{}", "x".repeat(20_000));
    for reply in [
        "HTTP/1.1 200 OK\r\n\r\n",
        "\r\n\r\n",
        "SSH-2.0\r\n\r\n",
        &endless,
    ] {
        let (connected, _server) =
            tokio::join!(connect_within(&socket, PATIENCE), answers(&listener, reply));
        assert!(matches!(connected, Err(Error::Protocol(_))), "{reply:.20}");
    }
    assert!(connect(&folder.path().join("nothing")).await.is_err());
}
