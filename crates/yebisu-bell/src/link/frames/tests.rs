use super::*;
use tokio::io::duplex;

fn frame(text: &str) -> Vec<u8> {
    let length = u32::try_from(text.len()).unwrap().to_be_bytes();
    [&length[..], text.as_bytes()].concat()
}

#[tokio::test]
async fn messages_come_out_as_they_went_in_however_they_are_cut() {
    let (mut far, near) = duplex(7);
    let text = "x".repeat(300);
    let expected = text.clone();
    let writing = tokio::spawn(async move {
        let mut writing = Writing::new(&mut far, 1_000);
        writing.send(&text).await.unwrap();
        writing.send(&"second").await.unwrap();
    });
    // The first bytes came together with the answer to the upgrade.
    let mut reading = Reading::new(near, frame("\"zeroth\""), 1_000);
    assert_eq!(reading.next::<String>().await.unwrap(), "zeroth");
    assert_eq!(reading.next::<String>().await.unwrap(), expected);
    assert_eq!(reading.next::<String>().await.unwrap(), "second");
    writing.await.unwrap();
    assert!(matches!(reading.next::<String>().await, Err(Error::Gone)));
}

/// The session asks for the next message again and again, between other things.
#[tokio::test]
async fn a_dropped_read_loses_nothing() {
    let (mut far, near) = duplex(1_024);
    let mut reading = Reading::new(near, Vec::new(), 1_000);
    for byte in frame("\"whole\"") {
        let early = timeout(
            std::time::Duration::from_millis(1),
            reading.next::<String>(),
        );
        assert!(early.await.is_err());
        far.write_all(&[byte]).await.unwrap();
    }
    assert_eq!(reading.next::<String>().await.unwrap(), "whole");
}

#[tokio::test]
async fn a_long_message_is_refused_by_its_length() {
    let (far, near) = duplex(1_024);
    let mut writing = Writing::new(far, 10);
    assert!(matches!(
        writing.send(&"123456789").await,
        Err(Error::Protocol(_))
    ));
    // Nothing of it was sent, so the next one is understood.
    writing.send(&"12345678").await.unwrap();
    let mut reading = Reading::new(near, Vec::new(), 9);
    assert!(matches!(
        reading.next::<String>().await,
        Err(Error::Protocol(_))
    ));
    let mut huge = Reading::new(tokio::io::empty(), vec![0xff; 4], MAX_FROM_SATELLITE);
    assert!(matches!(
        huge.next::<String>().await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn silence_ends_the_link_and_single_bytes_do_not() {
    let (mut far, near) = duplex(1_024);
    let mut reading = Reading::new(near, Vec::new(), 1_000);
    let began = Instant::now();
    let slow = async {
        for byte in frame("\"1234\"") {
            tokio::time::sleep(SILENCE / 2).await;
            far.write_all(&[byte]).await.unwrap();
        }
        far
    };
    let (message, far) = tokio::join!(reading.next::<String>(), slow);
    assert_eq!(message.unwrap(), "1234");
    assert!(began.elapsed() > SILENCE);
    let began = Instant::now();
    assert!(matches!(reading.next::<String>().await, Err(Error::Gone)));
    assert_eq!(began.elapsed().as_secs(), SILENCE.as_secs());
    drop(far);
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_reads_nothing_ends_the_link() {
    let (far, _near) = duplex(4);
    let mut writing = Writing::new(far, 1_000);
    assert!(matches!(writing.send(&"12345678").await, Err(Error::Gone)));
}

/// An error may be logged, and what cannot be parsed may be a question.
#[tokio::test]
async fn an_error_repeats_nothing_of_a_message() {
    let secret = frame("{\"secret\": ");
    let mut reading = Reading::new(tokio::io::empty(), secret, 1_000);
    let error = reading.next::<serde_json::Value>().await.unwrap_err();
    assert!(!format!("{error} {error:?}").contains("secret"));
}
