//! A hub without a way to Apple, as after its sleep or in another network. A
//! question must be told within seconds of the way being there again.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::{Apple, ok, say};
use push_support::{Setup, device, statuses};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    time::Instant,
};
use yebisu_bell::push::Pace;
use yebisu_bell_core::record::PushStatus;

/// An address where nobody listens yet.
async fn nobody() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap()
}

/// From now on `address` leads to `target`.
async fn open(address: SocketAddr, target: SocketAddr) {
    let listener = TcpListener::bind(address).await.unwrap();
    tokio::spawn(async move {
        while let Ok((mut near, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut far = TcpStream::connect(target).await.unwrap();
                let _ = copy_bidirectional(&mut near, &mut far).await;
            });
        }
    });
}

#[tokio::test]
async fn a_question_is_told_as_soon_as_there_is_a_way() {
    let apple = Apple::start(|_| ok()).await;
    let address = nobody().await;
    let setup = Setup {
        // The real pauses, of which the first is fifteen seconds.
        pace: Pace::default(),
        ..Setup::of(vec![device(1), device(2)])
    };
    let hub = setup.start_at(address);
    hub.ask(1).await;
    hub.ask(2).await;
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    let tried = hub.record.attempts();
    let question = push_support::question(1);
    let about = |attempts: &[push_support::Attempt]| {
        attempts
            .iter()
            .filter(|one| one.question == Some(question))
            .count()
    };
    // Looking for a way costs no line: three attempts each, and that is all.
    assert_eq!(about(&tried), 6);
    assert!(
        statuses(&tried)
            .iter()
            .all(|(_, status)| *status == PushStatus::Unreachable)
    );

    open(address, apple.address).await;
    let began = Instant::now();
    apple
        .until(|seen| seen.iter().filter(|push| push.is("ask")).count() == 4)
        .await;
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
}

/// The way is there, and Apple itself has trouble. Asking it every second would
/// be of no use to anybody.
#[tokio::test]
async fn an_apple_in_trouble_is_left_alone_as_before() {
    let apple = Apple::start(|_| say(500, "")).await;
    let setup = Setup {
        pace: Pace {
            pause: Duration::from_millis(5),
            ..Pace::default()
        },
        ..Setup::of(vec![device(1)])
    };
    let hub = setup.start(&apple);
    hub.ask(1).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let asked = apple.seen().iter().filter(|push| push.is("ask")).count();
    assert_eq!(asked, 3);
}

/// The end of a question that the device has waits for the way as well.
#[tokio::test]
async fn a_notice_that_is_over_goes_away_after_an_outage() {
    let apple = Apple::start(|_| ok()).await;
    let address = nobody().await;
    let setup = Setup {
        pace: Pace::default(),
        ..Setup::of(vec![device(1)])
    };
    let hub = setup.start_at(address);
    hub.ask(1).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    // It never had this one, so there is nothing to take back.
    hub.close(1).await;
    hub.ask(2).await;
    open(address, apple.address).await;
    let seen = apple
        .until(|seen| seen.iter().any(|push| push.is("ask")))
        .await;
    assert!(!seen.iter().any(|push| push.is("gone")));
    hub.close(2).await;
    apple
        .until(|seen| seen.iter().any(|push| push.is("gone")))
        .await;
}
