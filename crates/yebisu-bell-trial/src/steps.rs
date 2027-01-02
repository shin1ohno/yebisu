//! Carries out one step of a schedule after the other.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Barrier;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

use crate::agent::{Agent, Named};
use crate::client::{Call, Ready, Reply};
use crate::directory::{current, is_ambiguous};
use crate::evidence::{Attempt, Evidence, Finding, Skipped, Span};
use crate::oracle::unpushed;
use crate::press::{Borrowed, envelope};
use crate::profile::fill_text;
use crate::schedule::{Alter, Ask, Pick, Press, Prompt, ReceiptMode, Schedule, Step};
use crate::wire::answer::{Answer, Verdict};
use crate::wire::card::Card;
use crate::wire::keys::Key;
use crate::world::{Pressed, World, locked};
use crate::{Error, Result, events, prompts, turns};

pub async fn run(world: &Arc<World>, schedule: &Schedule) -> Result<()> {
    for step in &schedule.steps {
        match step {
            Step::Together { steps } => together(world, steps).await?,
            step => single(world, step, None, false).await?,
        }
        world.revive().await?;
    }
    Ok(())
}

/// Every step waits at one gate; connections are opened before it.
async fn together(world: &Arc<World>, steps: &[Step]) -> Result<()> {
    if steps
        .iter()
        .any(|step| matches!(step, Step::Restart { .. } | Step::RestartLinked { .. }))
    {
        // What happened before the race must be in the record; only the race
        // itself is open.
        world.settle().await;
    }
    let gate = Arc::new(Barrier::new(steps.len()));
    let mut running = JoinSet::new();
    for step in steps {
        let (world, step, gate) = (world.clone(), step.clone(), gate.clone());
        running.spawn(async move {
            let ready = match &step {
                Step::Send { press, .. } => connect(&world, press).await,
                _ => None,
            };
            gate.wait().await;
            single(&world, &step, ready, true).await
        });
    }
    // All of them end before a failure is reported: an answer that is under way
    // must not be forgotten.
    let mut outcome = Ok(());
    while let Some(done) = running.join_next().await {
        let done = done.map_err(|_| Error::Task).flatten();
        outcome = outcome.and(done);
    }
    outcome
}

async fn connect(world: &World, press: &str) -> Option<Ready> {
    let pressed = locked(&world.presses, |presses| presses.get(press).cloned())?;
    let device = world.device(&pressed.device).ok()?;
    device.client().ok()?.ready().await.ok()
}

async fn single(world: &Arc<World>, step: &Step, ready: Option<Ready>, racing: bool) -> Result<()> {
    match step {
        // Checked by `Schedule::check`: groups do not nest.
        Step::Together { .. } => Err(Error::Shape("a schedule without nested groups")),
        Step::Ask(ask) => {
            start(world, ask).await?;
            wait_visible(world, &ask.question).await;
            Ok(())
        }
        Step::Burst { asks } => {
            for ask in asks {
                start(world, ask).await?;
            }
            for ask in asks {
                wait_visible(world, &ask.question).await;
            }
            Ok(())
        }
        Step::Press(plan) => press(world, plan).await,
        Step::Send { press, times } => {
            let mut ready = ready;
            for _ in 0..*times {
                send(world, press, ready.take()).await?;
            }
            Ok(())
        }
        Step::Terminal {
            question,
            how,
            settle,
        } => events::terminal(world, question, *how, *settle).await,
        Step::Report { question } => {
            let agent = locked(&world.agents, |agents| agents.get(question).cloned());
            if let Some(agent) = agent {
                agent.report_now();
                let limit = Instant::now() + Duration::from_millis(world.profile.settle_ms);
                while Instant::now() < limit && agent.is_answered() {
                    sleep(Duration::from_millis(2)).await;
                }
            }
            Ok(())
        }
        Step::Expire { question } => events::expire(world, question).await,
        Step::Restart { how } => events::restart(world, false, *how, racing).await,
        Step::RestartLinked { how } => events::restart(world, true, *how, racing).await,
        Step::Link { how, after_ms } => {
            world.break_link(*how, *after_ms).await;
            // What was asked meanwhile comes through now.
            for question in unseen(world) {
                wait_visible(world, &question).await;
            }
            Ok(())
        }
        Step::Endorse { device, by, how } => world.endorse(device, by, *how).await,
        Step::Cut { press, at } => events::cut(world, press, *at).await,
        Step::Revoke { device, by_itself } => events::revoke(world, device, *by_itself).await,
        Step::Pair { device, confirm } => world.pair(device, *confirm).await,
        Step::Hold { device } => {
            world.device(device)?.hold();
            Ok(())
        }
        Step::Release { device, order } => {
            world.device(device)?.release(*order);
            Ok(())
        }
        Step::Apple { device, answers } => {
            world.apple.script(device, answers);
            Ok(())
        }
        Step::Arrive { device, question } => {
            arrive(world, device, question).await;
            Ok(())
        }
        Step::Read { device, question } => crate::attack::read(world, device, question).await,
        Step::Token { device } => world.new_token(device).await,
        Step::Clock { device, by_ms } => {
            world.device(device)?.move_clock(*by_ms);
            Ok(())
        }
        Step::Receipts { device, how } => {
            let device = world.device(device)?;
            let uploaded = match how {
                ReceiptMode::Send => device.upload(&device.everyday, false).await,
                ReceiptMode::Again => device.upload(&device.everyday, true).await,
                ReceiptMode::Forged => device.upload(&Key::new()?, false).await,
            };
            note_failure(world, uploaded, "receipts_failed");
            Ok(())
        }
        Step::Malformed {
            device,
            question,
            how,
        } => crate::attack::malformed(world, device, question, *how).await,
        Step::Probe { how, device } => crate::attack::probe(world, device, *how).await,
        Step::Guess { count } => crate::attack::guess(world, *count).await,
        Step::ForgedPush {
            device,
            question,
            how,
        } => crate::attack::forged_push(world, device, question, *how),
        Step::Pause { ms } => {
            sleep(Duration::from_millis(*ms)).await;
            Ok(())
        }
    }
}

async fn arrive(world: &World, device: &str, question: &str) {
    let Some(episode) = current(&world.book, question) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_millis(world.profile.visible_ms);
    while Instant::now() < deadline {
        let arrived = world.book.with(|evidence| {
            evidence.pushes.iter().any(|push| {
                push.device == device && push.question == episode.id && push.status == 200
            })
        });
        if arrived {
            return;
        }
        sleep(Duration::from_millis(5)).await;
    }
    world.book.find(Finding::fault(
        "never_arrived",
        Some(question),
        format!("Apple never accepted a push of this question to {device}"),
    ));
}

pub fn note_failure(world: &World, outcome: Result<()>, code: &str) {
    if let Err(error) = outcome {
        world
            .book
            .find(Finding::fault(code, None, error.to_string()));
    }
}

async fn start(world: &Arc<World>, ask: &Ask) -> Result<()> {
    let name = ask.agent.as_deref().unwrap_or(&ask.question);
    let place = world.place(name, ask.linked).await?;
    turns::go_on(world, &place).await?;
    // One session does one thing after the other: the last tool is reported
    // before the next question, unless the schedule says otherwise.
    let earlier: Vec<Arc<Agent>> = locked(&world.agents, |agents| {
        let same = |agent: &&Arc<Agent>| Arc::ptr_eq(&agent.place, &place) && !agent.is_slow();
        agents.values().filter(same).cloned().collect()
    });
    let limit = Instant::now() + Duration::from_millis(world.profile.settle_ms);
    while Instant::now() < limit && earlier.iter().any(|agent| agent.is_answered()) {
        sleep(Duration::from_millis(2)).await;
    }
    drop(earlier);
    let mark = world.mark(ask.mark.as_deref().unwrap_or(&ask.question))?;
    let built = prompts::build(&ask.prompt, &mark, &place.directory);
    if matches!(ask.prompt, Prompt::Turn { .. }) {
        return turns::end(world, ask, place, &built, &mark).await;
    }
    let named = Named {
        question: &ask.question,
        agent: name,
        mark: &mark,
        slow: ask.slow_report,
        overtaken: ask.overtaken,
        linked: ask.linked,
    };
    let agent = Agent::ask(place, built, named, world.book.clone()).await?;
    locked(&world.agents, |agents| {
        agents.insert(ask.question.clone(), Arc::new(agent))
    });
    Ok(())
}

/// Open questions of the linked host that nobody could see when they were asked.
fn unseen(world: &World) -> Vec<String> {
    world.book.with(|evidence| {
        let asks = evidence.asks.iter();
        let open = asks.filter(|ask| ask.linked && ask.ended_at.is_none());
        let seen = |question: &str| {
            let mut episodes = evidence.episodes.iter();
            episodes.any(|episode| episode.question == question)
        };
        open.filter(|ask| !seen(&ask.question))
            .map(|ask| ask.question.clone())
            .collect()
    })
}

/// Until a card of this question was seen: in a push, or, when none comes, in
/// the state that an opened app loads.
async fn wait_visible(world: &World, question: &str) {
    let begin = Instant::now();
    let limit = Duration::from_millis(world.profile.visible_ms);
    let mut next_look = Duration::from_millis(400);
    let is_linked = world.is_linked(question);
    let linked = world.linked.get().filter(|_| is_linked);
    if linked.is_some_and(|linked| !linked.way.is_open()) {
        // Nobody can see it before the link is mended.
        return;
    }
    let life = world.book.with(|evidence| match &evidence.linked {
        Some(linked) if is_linked => linked.lives.len(),
        _ => evidence.lives.len(),
    });
    while begin.elapsed() < limit {
        let episode = current(&world.book, question).filter(|e| e.life + 1 == life);
        if let Some(episode) = episode {
            // Every device gets its push before the schedule goes on; a push
            // that never comes is judged at the end.
            let patience = begin.elapsed() + Duration::from_secs(1);
            let told = |e: &mut Evidence| {
                unpushed(e, &episode).is_empty()
                    && e.pushes
                        .iter()
                        .all(|push| push.question != episode.id || push.done)
            };
            while begin.elapsed() < patience && !world.book.with(told) {
                sleep(Duration::from_millis(3)).await;
            }
            return;
        }
        let ended = locked(&world.agents, |agents| {
            agents.get(question).is_some_and(|agent| agent.has_ended())
        });
        if ended {
            break;
        }
        if world.book.with(|e| is_ambiguous(e, question)) {
            // It was shown, and this runner cannot tell under which name.
            return;
        }
        if begin.elapsed() > next_look {
            next_look = begin.elapsed() + Duration::from_millis(400);
            for device in world.devices.values() {
                if device.look().await.is_ok() {
                    break;
                }
            }
        }
        sleep(Duration::from_millis(3)).await;
    }
    world.book.find(Finding::fault(
        "never_visible",
        Some(question),
        "no push and no state showed this question while its agent waited",
    ));
}

/// The card on this device; opens the app when no notice brought it.
pub async fn card_for(world: &World, device: &str, question: &str, fooled: bool) -> Option<Card> {
    let episode = current(&world.book, question)?;
    let id = &episode.id;
    let admitted = world.is_paired(device);
    let device = world.device(device).ok()?;
    if let Some(card) = device.card(id, fooled) {
        return Some(card);
    }
    if fooled {
        return None;
    }
    if !admitted {
        // Whoever holds this device got hold of the text in another way: this
        // is the attack with a stolen card.
        return Some(episode.card);
    }
    device.look().await.ok()?;
    device.card(id, false)
}

pub fn skip(world: &World, press: &str, question: &str, why: &str) {
    let at = world.book.now();
    world.book.with(|evidence| {
        evidence.skipped.push(Skipped {
            press: press.to_owned(),
            question: question.to_owned(),
            at,
            why: why.to_owned(),
        });
    });
}

async fn press(world: &World, plan: &Press) -> Result<()> {
    let give_up = |why: &str| {
        skip(world, &plan.press, &plan.question, why);
        Ok(())
    };
    let Some(mut card) = card_for(world, &plan.device, &plan.question, plan.fooled).await else {
        let is_reported = |skipped: &Skipped| {
            skipped.press == crate::attack::FORGING && skipped.question == plan.question
        };
        if plan.fooled && world.book.with(|e| e.skipped.iter().any(is_reported)) {
            return Ok(());
        }
        return give_up("the device has no card of this question");
    };
    let effects = card.parts.iter().flat_map(|part| &part.choices);
    if plan.pick == Pick::AllowMore && !effects.map(|c| &c.effect).any(|e| e == "allow_more") {
        // A card need not offer a lasting permission.
        return Ok(());
    }
    let device = world.device(&plan.device)?;
    // An answer's own words are secret too: they carry the question's mark.
    let mark = world.book.with(|evidence| {
        let ask = evidence.asks.iter().find(|a| a.question == plan.question);
        ask.map(|ask| ask.mark.clone()).unwrap_or_default()
    });
    let mut plan = plan.clone();
    plan.pick = mark_words(&plan.pick, &mark);
    let earlier = |name: &Option<String>| {
        let name = name.as_ref()?;
        locked(&world.presses, |presses| {
            presses.get(name).map(|p| p.envelope.request.clone())
        })
    };
    let id_of = |question: &str| current(&world.book, question).map(|episode| episode.id);
    if let Some(Alter::Question(other)) = &plan.alter
        && id_of(other).is_none()
    {
        // Whether somebody should have seen that one is its own question.
        let why = "nobody has seen the question to move this answer to";
        skip(world, &plan.press, other, why);
        return Ok(());
    }
    let borrowed = Borrowed {
        digest: plan
            .digest_of
            .as_ref()
            .and_then(|other| current(&world.book, other))
            .map(|episode| episode.card.digest),
        request: earlier(&plan.request_of),
        question: match &plan.alter {
            Some(Alter::Question(other)) => id_of(other),
            _ => None,
        },
        device: match &plan.alter {
            Some(Alter::Device(other)) => Some(crate::wire::frame::hex(&world.device(other)?.id())),
            _ => None,
        },
    };
    if plan.fooled {
        // The person sees the forged text, but the push named the real host.
        card.host = crate::wire::frame::hex(&device.hub());
    }
    match envelope(&device, &card, &plan, borrowed) {
        Ok(envelope) => {
            device.note(&card.question, "pressed");
            let pressed = Pressed {
                device: plan.device.clone(),
                envelope,
                session_of: plan.session_of.clone(),
            };
            locked(&world.presses, |presses| {
                presses.insert(plan.press.clone(), pressed)
            });
            Ok(())
        }
        Err(error) => give_up(&error.to_string()),
    }
}

fn mark_words(pick: &Pick, mark: &str) -> Pick {
    let fill = |text: &String| fill_text(text, &[("mark", mark)]);
    match pick {
        Pick::Reply(text) => Pick::Reply(fill(text)),
        Pick::Words(words) => Pick::Words(words.iter().map(fill).collect()),
        other => other.clone(),
    }
}

pub async fn send(world: &World, press: &str, ready: Option<Ready>) -> Result<()> {
    let Some(pressed) = locked(&world.presses, |presses| presses.get(press).cloned()) else {
        // The press itself was impossible and is reported already.
        return Ok(());
    };
    let bearer = match &pressed.session_of {
        Some(name) => world.device(name)?.bearer().await.ok(),
        None => None,
    };
    let body = serde_json::to_vec(&pressed.envelope)?;
    let sent = Sent {
        press,
        device: &pressed.device,
        envelope: &pressed.envelope,
        broken: None,
        bearer: bearer.as_deref(),
    };
    post_answer(world, sent, body, ready).await
}

pub struct Sent<'a> {
    pub press: &'a str,
    pub device: &'a str,
    pub envelope: &'a Answer,
    pub broken: Option<&'a str>,
    pub bearer: Option<&'a str>,
}

pub async fn post_answer(
    world: &World,
    sent: Sent<'_>,
    body: Vec<u8>,
    ready: Option<Ready>,
) -> Result<()> {
    let client = world.device(sent.device)?.client()?;
    let call = Call::post("/v1/answer", body).bearer(sent.bearer);
    let from = world.book.now();
    let mut reply = match ready {
        Some(ready) => ready.call(call.clone()).await,
        None => client.call(call.clone()).await,
    };
    // The same bytes again, as the contract tells a device to do. The program
    // sees one press.
    for _ in 0..3 {
        let Some(pause) = reply.as_ref().ok().and_then(Reply::pause) else {
            break;
        };
        sleep(pause).await;
        reply = client.call(call.clone()).await;
    }
    let to = world.book.now();
    let reply = reply.unwrap_or(Reply {
        status: 0,
        body: Vec::new(),
        retry_after: None,
    });
    world.book.with(|evidence| {
        evidence.attempts.push(Attempt {
            press: sent.press.to_owned(),
            device: sent.device.to_owned(),
            envelope: sent.envelope.clone(),
            broken: sent.broken.map(str::to_owned),
            genuine: None,
            content: String::new(),
            span: Span { from, to },
            status: reply.status,
            verdict: serde_json::from_slice::<Verdict>(&reply.body).ok(),
        });
    });
    Ok(())
}
