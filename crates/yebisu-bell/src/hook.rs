//! `yebisu-bell hook claude`: the short-lived program that Claude Code starts
//! for its hooks.
//!
//! For a permission request it waits, beside the terminal dialog, until a
//! device answers, and prints that one decision. Its output is bound to that
//! one request, so it cannot answer another question. For every other event it
//! says what happened and leaves at once.
//!
//! Whatever goes wrong, it exits with 0 and prints nothing, neither to stdout
//! nor to stderr. The agent then behaves as if nothing were installed.
//!
//! It starts for every tool call, so there is no runtime, no configuration
//! file and no thread in here: one `poll` waits for everything.

mod input;
pub(crate) mod link;
pub(crate) mod process;
mod wait;
pub(crate) mod wire;

use input::Input;
use link::{Link, Step};
use serde_json::Value;
use std::{
    ffi::OsString,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};
use wait::Wait;
use wire::{Hello, Left, MAX_FRAME, Note, Order};

/// The agent closes the input right after writing it.
const INPUT: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_millis(200);
const SEND: Duration = Duration::from_secs(1);
/// The listener says at once whether it wants the client to wait, unless the
/// machine has no time for it. Beside a dialog that is drawn, waiting is free.
const FIRST_ORDER: Duration = Duration::from_secs(30);
/// The same, when this may be a run without a dialog, which waiting would stop.
const FIRST_ORDER_UNSURE: Duration = Duration::from_secs(1);
/// The same, while waiting hides the dialog: a stuck daemon may not cost more.
const FIRST_ORDER_HIDDEN: Duration = Duration::from_millis(300);
/// The listener repeats itself every second while the dialog is hidden.
const NEXT_ORDER_HIDDEN: Duration = Duration::from_secs(5);
/// The agent reads its hooks' output all the time.
const PRINT: Duration = Duration::from_secs(5);

/// Runs `hook claude [--state DIR]`; `arguments` are what follows `hook`.
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    // A panic would print to stderr and exit with 101.
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    // `None` means that something was missing, and there is nobody to tell.
    let _ = run(arguments);
    ExitCode::SUCCESS
}

fn run(arguments: impl IntoIterator<Item = OsString>) -> Option<()> {
    let mut arguments = arguments.into_iter();
    if arguments.next()? != "claude" {
        return None;
    }
    let state = match arguments.next() {
        Some(flag) if flag == "--state" => PathBuf::from(arguments.next()?),
        Some(_) => return None,
        None => crate::paths::locate().ok()?,
    };
    let wait = Wait::new()?;
    let input = Input::read(&wait, Instant::now() + INPUT)?;
    let question = input.is_question();
    let mut hello = Hello {
        v: wire::VERSION,
        event: input.event()?,
        payload: input.payload()?,
        env: process::variables(),
        pid: std::process::id(),
        started: None,
        parents: Vec::new(),
    };
    if question || input.is_turn_end() {
        hello.started = process::started(hello.pid);
        hello.parents = process::parents(wait.parent());
    }
    let hidden = input.is_hidden();
    let first = match hello.asks_somebody() {
        // Waiting for the listener's word would already delay a script.
        _ if !question => None,
        Some(false) => None,
        _ if hidden => Some(FIRST_ORDER_HIDDEN),
        Some(true) => Some(FIRST_ORDER),
        None => Some(FIRST_ORDER_UNSURE),
    };
    let mut link = Link::connect(&state, &wait, Instant::now() + CONNECT)?;
    // A long question does not fit into the socket of a listener without time.
    let patience = first.unwrap_or(SEND).max(SEND);
    link.send(&hello, MAX_FRAME, &wait, Instant::now() + patience)?;
    if let Some(first) = first {
        attend(&mut link, &wait, first, hidden);
    }
    Some(())
}

/// Waits for the one order that ends this process, and at most `first` for any.
fn attend(link: &mut Link, wait: &Wait, first: Duration, hidden: bool) {
    let mut patience = Some(Instant::now() + first);
    loop {
        match link.order(wait, patience) {
            Step::Order(Order::Hold) => {
                patience = hidden.then(|| Instant::now() + NEXT_ORDER_HIDDEN);
            }
            Step::Order(Order::Write { line }) => return deliver(link, wait, &line),
            Step::Order(Order::Release) | Step::Ended => return,
            Step::Left(why) => {
                link.say(Note::Left { why }, wait);
                return;
            }
        }
    }
}

/// Prints the decision, unless the agent has stopped listening. The listener
/// must know before the first byte that printing begins, so that a client that
/// vanishes earlier has certainly not answered.
fn deliver(link: &mut Link, wait: &Wait, line: &str) {
    if !is_decision(line) {
        return;
    }
    if let Some(why) = wait.gone() {
        link.say(Note::Left { why }, wait);
        return;
    }
    if link.say(Note::Writing, wait).is_none() {
        // The daemon died with the answer half handed over. Printing now would
        // apply an answer that its record can never confirm.
        return;
    }
    let printed = wait.print(format!("{line}\n").as_bytes(), Instant::now() + PRINT);
    // The agent stops a hook only after it has settled the question otherwise.
    let taken = printed && wait.gone() != Some(Left::Stopped);
    link.say(
        if taken {
            Note::Written
        } else {
            Note::NotWritten
        },
        wait,
    );
}

/// Whether `line` is one JSON object that decides a permission request. The
/// agent ignores anything else, so printing it would only make noise.
pub(crate) fn is_decision(line: &str) -> bool {
    if line.contains('\n') {
        return false;
    }
    serde_json::from_str::<Value>(line).is_ok_and(|line| {
        let output = &line["hookSpecificOutput"];
        output["hookEventName"] == wire::PERMISSION_REQUEST && output["decision"].is_object()
    })
}
