use super::*;
use crate::{
    origin::{
        Changes, Screen,
        terminal::{Pending, Place},
    },
    testing::Paired,
};
use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};
use tokio::sync::Semaphore;

/// Writes down what is typed, one input for every permit of `go`.
struct Slow {
    typed: Mutex<Vec<String>>,
    go: Semaphore,
}

impl Terminals for Slow {
    fn screen(&self, _: AgentKey, _: Option<u64>, _: Duration) -> Pending<'_, Screen> {
        Box::pin(async { Err(Error::Unsupported("no screen")) })
    }

    fn input(&self, agent: AgentKey, input: Input, _: Right) -> Pending<'_, ()> {
        Box::pin(async move {
            if let Ok(go) = self.go.acquire().await {
                go.forget();
            }
            if let (AgentKey::Session(agent), Input::Text(text)) = (agent, input) {
                let mut typed = self.typed.lock().unwrap_or_else(PoisonError::into_inner);
                typed.push(format!("{agent}:{text}"));
            }
            Ok(())
        })
    }

    fn changes(&self, _: Place) -> Pending<'_, Changes> {
        Box::pin(async { Err(Error::Unsupported("no changes")) })
    }
}

struct Bench {
    slow: Arc<Slow>,
    terminals: Arc<dyn Terminals>,
    running: JoinSet<()>,
    typing: Typing,
    paired: Paired,
}

type Reply = oneshot::Receiver<Result<()>>;

impl Bench {
    fn new() -> Self {
        let slow = Arc::new(Slow {
            typed: Mutex::default(),
            go: Semaphore::new(0),
        });
        Self {
            terminals: slow.clone(),
            slow,
            running: JoinSet::new(),
            typing: Typing::default(),
            paired: Paired::new(),
        }
    }

    fn press(&mut self, agent: &str, text: &str) -> Reply {
        self.press_as(agent, text, Turn::new(Duration::from_secs(60)))
    }

    fn press_as(&mut self, agent: &str, text: &str, turn: Turn) -> Reply {
        let (reply, result) = oneshot::channel();
        let agent = AgentKey::Session(agent.to_owned());
        let input = Input::Text(text.to_owned());
        self.typing.input(
            &self.terminals,
            &mut self.running,
            agent,
            (input, self.paired.right(Paired::DEVICE)),
            turn,
            reply,
        );
        result
    }

    fn typed(&self) -> Vec<String> {
        let typed = self.slow.typed.lock();
        typed.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// `None` when it was typed, else why not.
async fn refusal(reply: Reply) -> Option<String> {
    match reply.await {
        Ok(result) => result.err().map(|error| error.to_string()),
        Err(_) => Some("dropped".to_owned()),
    }
}

/// Lets the workers go on as far as they can, and time a little.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

fn behind() -> Option<String> {
    Some(BEHIND_A_LOST_ONE.to_string())
}

#[tokio::test(start_paused = true)]
async fn nothing_follows_an_input_that_cannot_be_typed() {
    let mut bench = Bench::new();
    bench.slow.go.add_permits(9);
    let first = bench.press("a", "1");
    let bad = bench.press("a", "\u{1b}[A");
    let enter = bench.press("a", "\n");
    assert_eq!(refusal(first).await, None);
    let refused = refusal(bad).await;
    assert!(refused.is_some() && refused != behind());
    assert_eq!(refusal(enter).await, behind());
    // Pressed after the person has heard of it.
    settle().await;
    let again = bench.press("a", "2");
    assert_eq!(refusal(again).await, None);
    assert_eq!(bench.typed(), ["a:1", "a:2"]);
}

#[tokio::test(start_paused = true)]
async fn nothing_follows_an_input_that_was_given_up() {
    let mut bench = Bench::new();
    let slow = bench.press("a", "1");
    let old = Turn::new(Duration::from_millis(5));
    let given_up = bench.press_as("a", "down", old);
    let enter = bench.press("a", "\n");
    tokio::time::sleep(Duration::from_millis(6)).await;
    bench.slow.go.add_permits(9);
    assert_eq!(refusal(slow).await, None);
    assert_eq!(refusal(given_up).await.as_deref(), Some("dropped"));
    assert_eq!(refusal(enter).await, behind());
    assert_eq!(bench.typed(), ["a:1"]);
}

#[tokio::test(start_paused = true)]
async fn nothing_follows_an_input_that_a_terminal_kept_for_too_long() {
    let mut bench = Bench::new();
    let stuck = bench.press("a", "down");
    settle().await;
    let enter = bench.press("a", "\n");
    assert_eq!(refusal(stuck).await, Some(TOO_SLOW.to_string()));
    assert_eq!(refusal(enter).await, behind());
    bench.slow.go.add_permits(9);
    settle().await;
    let again = bench.press("a", "x");
    assert_eq!(refusal(again).await, None);
    assert_eq!(bench.typed(), ["a:x"]);
}

#[tokio::test(start_paused = true)]
async fn nothing_follows_an_input_that_found_no_place() {
    let mut bench = Bench::new();
    let mut held = vec![bench.press("a", "0")];
    settle().await;
    held.extend((0..WAITING).map(|_| bench.press("a", "0")));
    // Pressed before the refusal, but it arrives when there is room again.
    let early = Turn::new(Duration::from_secs(60));
    let refused = bench.press("a", "down");
    assert_eq!(refusal(refused).await, Some(TOO_MANY.to_string()));
    bench.slow.go.add_permits(WAITING + 9);
    for reply in held {
        assert_eq!(refusal(reply).await, None);
    }
    let enter = bench.press_as("a", "\n", early);
    assert_eq!(refusal(enter).await, behind());
    settle().await;
    let again = bench.press("a", "x");
    assert_eq!(refusal(again).await, None);
    assert_eq!(bench.typed().len(), WAITING + 2);
}

#[tokio::test(start_paused = true)]
async fn only_so_many_terminals_are_typed_into_at_once() {
    let mut bench = Bench::new();
    let mut held = Vec::new();
    for number in 0..TERMINALS {
        held.push(bench.press(&format!("t{number}"), "1"));
        held.push(bench.press(&format!("t{number}"), "2"));
    }
    settle().await;
    let refused = bench.press("other", "1");
    assert_eq!(refusal(refused).await, Some(TOO_MANY.to_string()));
    // Those that have a worker still take more, and in order.
    held.push(bench.press("t0", "3"));
    bench.slow.go.add_permits(2 * TERMINALS + 2);
    for reply in held {
        assert_eq!(refusal(reply).await, None);
    }
    let of_first: Vec<String> = bench
        .typed()
        .into_iter()
        .filter(|typed| typed.starts_with("t0:"))
        .collect();
    assert_eq!(of_first, ["t0:1", "t0:2", "t0:3"]);
    // Now all are idle, and another one takes their place.
    settle().await;
    let other = bench.press("other", "1");
    assert_eq!(refusal(other).await, None);
    assert_eq!(bench.typing.typists.len(), 1);
    settle().await;
    while bench.running.try_join_next().is_some() {}
    assert_eq!(bench.running.len(), 1, "idle workers do not end");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_typed_for_a_device_that_was_removed() {
    let mut bench = Bench::new();
    let typing = bench.press("a", "1");
    settle().await;
    let waiting = bench.press("a", "2");
    bench.paired.remove(Paired::DEVICE);
    // The one that the terminal already has is not over.
    assert!(!bench.paired.rests(Duration::from_secs(5)).await);
    bench.slow.go.add_permits(9);
    assert_eq!(refusal(typing).await, None);
    assert!(bench.paired.rests(Duration::from_secs(5)).await);
    assert_eq!(refusal(waiting).await, Some(NO_RIGHT.to_string()));
    assert_eq!(bench.typed(), ["a:1"]);
}

/// The server may have the input and type it when it goes on.
#[tokio::test(start_paused = true)]
async fn what_a_terminal_kept_for_too_long_is_not_over() {
    let mut bench = Bench::new();
    let stuck = bench.press("a", "1");
    assert_eq!(refusal(stuck).await, Some(TOO_SLOW.to_string()));
    assert!(bench.paired.rests(Duration::from_secs(5)).await);
    bench.paired.remove(Paired::DEVICE);
    assert!(!bench.paired.rests(Duration::from_secs(5)).await);
}
