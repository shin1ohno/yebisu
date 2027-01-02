//! A question in the last message of a turn. Nobody waits for its answer but
//! the session itself, at its prompt, so it is only shown.

use super::{
    Shared,
    asker::Asker,
    book::{News, Page},
    connection::{Heard, attended, prints, terminal},
    keep::{self, Kept},
    status::{self, Status},
    watch::Watch,
};
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, sleep};

/// How long the session may take to come to rest after its hook has started. It
/// said so 33 ms before that, or 33 ms after (measured with 2.1.358).
const REST: Duration = Duration::from_millis(1_500);
const REST_LOOK: Duration = Duration::from_millis(50);
/// A message that was typed while the agent worked begins the next turn 5 ms
/// after the last one has ended.
const NEXT: Duration = Duration::from_millis(300);

/// `heard` is the `Stop` of a session's own turn, and has been reported.
pub(super) async fn ended(
    shared: Arc<Shared>,
    heard: Heard,
    same_numbers: bool,
    seen_mono_ms: u64,
) {
    let Heard {
        hello,
        subject,
        folder,
        ..
    } = heard;
    // One without a terminal of its own has other ways to its person.
    let somebody = match hello.asks_somebody() {
        _ if hello.is_detached() => false,
        Some(somebody) => somebody,
        None => !prints(&hello).await,
    };
    if !somebody {
        return;
    }
    // Most turns ask nothing, so this comes first. A report that arrives
    // meanwhile finds no question; the session's own status makes up for it.
    let adapter = shared.context.adapter.clone();
    let payload = hello.payload.clone();
    let asks = move || adapter.turn_ended(payload.get().as_bytes());
    let Ok(Some(ask)) = tokio::task::spawn_blocking(asks).await else {
        return;
    };
    let session = subject.session.clone();
    let mut page = shared.book.open(shared.episode(), subject);
    let asker = hello.seen_agent().filter(|_| same_numbers).map(Asker::new);
    let status = status::file(&hello.env, hello.agent());
    let mut watch = Watch::of_turn_end(status, session.clone(), asker);
    if !rests(&mut page, &mut watch).await {
        return;
    }
    let (place, attended) = tokio::join!(terminal(&shared, &hello, session), attended(&hello));
    let kept = Kept {
        episode: page.episode(),
        place,
        attended,
        folder,
        ask,
        page,
        watch,
        seen_mono_ms,
    };
    keep::terminal_only(shared, kept).await;
}

/// Whether the session has come to rest, and nothing makes it go on at once.
async fn rests(page: &mut Page, watch: &mut Watch) -> bool {
    let until = Instant::now() + REST;
    let mut last = false;
    loop {
        let view = watch.look(Vec::new()).await;
        if view.gone {
            return false;
        }
        let pause = match (view.status, last) {
            (Some(Status::Busy), _) if last || Instant::now() >= until => return false,
            (Some(Status::Busy), _) => REST_LOOK,
            (_, true) => return true,
            (_, false) => {
                last = true;
                NEXT
            }
        };
        tokio::select! {
            biased;
            news = page.news.recv() => if news != Some(News::Look) {
                return false;
            },
            () = sleep(pause) => {}
        }
    }
}
