use super::*;
use yebisu_bell_core::id::QuestionId;

const SOON: Duration = Duration::from_secs(20);

fn request() -> (OriginRequest, oneshot::Receiver<crate::Result<String>>) {
    let (reply, result) = oneshot::channel();
    let question = QuestionId::from_bytes([1; 16]);
    (OriginRequest::Evidence { question, reply }, result)
}

fn owner(patience: Duration) -> (Way, mpsc::Receiver<Posted>) {
    let (requests, posted) = mpsc::channel(1);
    (Way::Owner { requests, patience }, posted)
}

type Asked = tokio::task::JoinHandle<Result<crate::Result<String>, NoResult>>;

fn ask(way: &Way) -> Asked {
    let way = way.clone();
    tokio::spawn(async move {
        let (request, result) = request();
        way.send(request, result).await
    })
}

/// How a request ended for whoever asked.
async fn ended(asked: Asked) -> Option<NoResult> {
    asked.await.ok()?.err()
}

fn answer(request: OriginRequest) -> bool {
    match request {
        OriginRequest::Evidence { reply, .. } => reply.send(Ok("text".to_owned())).is_ok(),
        _ => false,
    }
}

#[tokio::test(start_paused = true)]
async fn what_waits_too_long_is_refused_and_never_begun() {
    let (way, mut posted) = owner(Duration::from_secs(10));
    let asked = ask(&way);
    // Nobody looks at it, and still its sender hears in time.
    assert_eq!(ended(asked).await, Some(NoResult::Refused));
    let late = posted.recv().await;
    assert!(late.is_some_and(|late| !late.turn.take()));
}

#[tokio::test(start_paused = true)]
async fn what_was_begun_in_time_may_take_longer() {
    let (way, mut posted) = owner(Duration::from_secs(10));
    let asked = ask(&way);
    let Some(Posted { request, turn }) = posted.recv().await else {
        panic!("nothing came");
    };
    tokio::time::sleep(Duration::from_secs(9)).await;
    assert!(turn.take() && !turn.take(), "a turn is taken once");
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(turn.is_over() && !asked.is_finished());
    assert!(answer(request));
    assert!(matches!(asked.await, Ok(Ok(Ok(text))) if text == "text"));
}

/// The owner task can end at any moment. What it had begun may have happened;
/// what it had not begun has not.
#[tokio::test(start_paused = true)]
async fn an_end_without_a_word_is_lost_only_when_it_was_begun() {
    for begun in [false, true] {
        for late in [false, true] {
            let (way, mut posted) = owner(Duration::from_secs(10));
            let asked = ask(&way);
            let Some(Posted { request, turn }) = posted.recv().await else {
                panic!("nothing came");
            };
            assert!(!begun || turn.take());
            if late {
                tokio::time::sleep(Duration::from_secs(11)).await;
            }
            drop(request);
            let expected = if begun {
                NoResult::Lost
            } else {
                NoResult::Refused
            };
            assert_eq!(ended(asked).await, Some(expected), "{begun} {late}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_goes_away_gives_the_request_up() {
    let (way, mut posted) = owner(Duration::from_secs(10));
    let asked = ask(&way);
    let Some(Posted { turn, .. }) = posted.recv().await else {
        panic!("nothing came");
    };
    asked.abort();
    assert!(asked.await.is_err());
    assert!(!turn.is_over() && !turn.take());
}

#[tokio::test(start_paused = true)]
async fn a_full_or_closed_queue_refuses_at_once() {
    let (way, posted) = owner(Duration::from_secs(10));
    let first = ask(&way);
    tokio::task::yield_now().await;
    let before = Instant::now();
    assert_eq!(ended(ask(&way)).await, Some(NoResult::Refused));
    assert_eq!(before, Instant::now());
    drop(posted);
    assert_eq!(ended(first).await, Some(NoResult::Refused));
    assert_eq!(ended(ask(&way)).await, Some(NoResult::Refused));

    // A link has only the queue, so what it drops may have happened.
    let (requests, mut queue) = mpsc::channel(1);
    let way = Way::Queue(requests);
    let asked = ask(&way);
    drop(queue.recv().await);
    assert_eq!(ended(asked).await, Some(NoResult::Lost));
    drop(queue);
    assert_eq!(ended(ask(&way)).await, Some(NoResult::Refused));
}

/// Both sides reach for the turn in the same moment, many times.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_is_taken_or_refused_and_never_both() {
    let (mut taken, mut refused) = (0, 0);
    for round in 0..500_u64 {
        let patience = Duration::from_micros(1_000 + round % 50 * 20);
        let (way, mut posted) = owner(patience);
        let asked = ask(&way);
        let Ok(Some(Posted { request, turn })) = tokio::time::timeout(SOON, posted.recv()).await
        else {
            panic!("nothing came");
        };
        let owner = std::thread::spawn(move || {
            while !turn.is_over() {
                // The last look before the end is what this test is about.
                if turn.until - Instant::now() < Duration::from_micros(200) {
                    break;
                }
                std::hint::spin_loop();
            }
            let took = turn.take();
            let heard = took && answer(request);
            (took, heard)
        });
        let result = asked.await;
        let Ok((took, heard)) = owner.join() else {
            panic!("the owner failed");
        };
        match result {
            Ok(Ok(_)) => {
                assert!(took && heard);
                taken += 1;
            }
            Ok(Err(NoResult::Refused)) => {
                assert!(!took, "refused, and then it happened");
                refused += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    println!("{taken} taken, {refused} refused");
}
