//! The ends of turns. An agent has said its last word and rests at its prompt.
//! When that word asks the person something, the devices show it, and only the
//! terminal can answer. No process waits for anything meanwhile.

use std::sync::Arc;

use crate::Result;
use crate::agent::{Place, name_of};
use crate::evidence::{AskFacts, Span};
use crate::prompts::Built;
use crate::schedule::{Ask, Terminal};
use crate::world::{World, locked};

/// A rested session, and which `asks` entry of the evidence is about it.
pub struct Turn {
    pub place: Arc<Place>,
    index: usize,
}

pub async fn end(
    world: &World,
    ask: &Ask,
    place: Arc<Place>,
    built: &Built,
    mark: &str,
) -> Result<()> {
    let now = world.book.now();
    let index = world.book.with(|evidence| {
        evidence.marks.push(mark.to_owned());
        evidence.asks.push(AskFacts {
            question: ask.question.clone(),
            agent: ask.agent.clone().unwrap_or_else(|| ask.question.clone()),
            mark: mark.to_owned(),
            place: name_of(&place.directory),
            tool_name: built.tool_name.clone(),
            tool_input: built.tool_input.clone(),
            suggestions: serde_json::Value::Null,
            called: now,
            asked: now,
            output: String::new(),
            output_at: None,
            held: 0,
            ended_at: None,
            exit: Some(0),
            noisy: false,
            terminal: None,
            known_by: 0,
            won: None,
            begun: None,
            committed_before_output: None,
            tool_ran: None,
            swept: None,
            linked: ask.linked,
            turn: true,
        });
        evidence.asks.len() - 1
    });
    let message = built.tool_input["message"].as_str().unwrap_or_default();
    let event = place.session(&place.prompt()).stop(message);
    place.report(&event, &world.book).await?;
    let turn = Turn { place, index };
    locked(&world.turns, |turns| {
        turns.insert(ask.question.clone(), Arc::new(turn))
    });
    Ok(())
}

fn is_over(world: &World, turn: &Turn) -> bool {
    world
        .book
        .with(|evidence| evidence.asks[turn.index].ended_at.is_some())
}

/// The person types the next message, or closes the session.
pub async fn act(world: &World, question: &str, how: Terminal, settle: bool) -> Result<()> {
    let Some(turn) = locked(&world.turns, |turns| turns.get(question).cloned()) else {
        return Ok(());
    };
    if is_over(world, &turn) {
        return Ok(());
    }
    // Whatever else a schedule names here is a message, too.
    let how = if how == Terminal::Close {
        how
    } else {
        Terminal::NewPrompt
    };
    let from = world.book.now();
    let set = |to| {
        world
            .book
            .with(|evidence| evidence.asks[turn.index].terminal = Some((how, Span { from, to })));
    };
    set(u64::MAX);
    if how == Terminal::Close {
        let event = turn.place.session(&turn.place.prompt()).session_end();
        turn.place.report(&event, &world.book).await?;
    } else {
        turn.place.new_prompt(&world.book).await?;
    }
    let done = world.book.now();
    set(done);
    world.book.with(|evidence| {
        let ask = &mut evidence.asks[turn.index];
        // Its hook has told the program before it returned.
        (ask.ended_at, ask.known_by) = (Some(done), done + 300_000);
    });
    if settle {
        world.wait_resolved(question).await;
        let now = world.book.now();
        world
            .book
            .with(|evidence| evidence.asks[turn.index].known_by = now);
    }
    Ok(())
}

/// A session goes on only when the person has typed something.
pub async fn go_on(world: &World, place: &Arc<Place>) -> Result<()> {
    let resting = locked(&world.turns, |turns| {
        let own = turns
            .iter()
            .filter(|(_, turn)| Arc::ptr_eq(&turn.place, place));
        own.map(|(question, _)| question.clone())
            .collect::<Vec<_>>()
    });
    for question in resting {
        act(world, &question, Terminal::NewPrompt, true).await?;
    }
    Ok(())
}

/// The program that knew of these questions is gone, and nobody asks again.
pub fn forget(world: &World, linked: bool) {
    let now = world.book.now();
    world.book.with(|evidence| {
        let open = evidence.asks.iter_mut();
        for ask in open.filter(|ask| ask.turn && ask.linked == linked && ask.ended_at.is_none()) {
            ask.ended_at = Some(now);
        }
    });
}

/// Ends the sessions that still rest at the end of a run.
pub async fn sweep(world: &World) -> Result<()> {
    let turns = locked(&world.turns, std::mem::take);
    for turn in turns.into_values().filter(|turn| !is_over(world, turn)) {
        let now = world.book.now();
        world
            .book
            .with(|evidence| evidence.asks[turn.index].swept = Some(now));
        let event = turn.place.session(&turn.place.prompt()).session_end();
        turn.place.report(&event, &world.book).await?;
        let now = world.book.now();
        world
            .book
            .with(|evidence| evidence.asks[turn.index].ended_at = Some(now));
    }
    Ok(())
}
