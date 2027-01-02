//! Owns the hook process of one question: what it wrote, when it ended, and
//! what the agent does with its decision.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use std::sync::Arc;

use crate::Result;
use crate::blocking::blocking;
use crate::evidence::{Finding, Micros, Span, Winner};
use crate::program::terminate;
use crate::prompts::{Decision, Heard, hear};
use crate::record;
use crate::schedule::Terminal;
use crate::world::locked;

use super::Pending;

const LONGEST_OUTPUT: usize = 256 * 1024;

/// What the terminal does to the hook process; answered when it is done.
pub enum Order {
    Kill(oneshot::Sender<()>),
    /// SIGTERM, and SIGKILL after 1.5 s, as Claude Code does.
    Terminate(oneshot::Sender<()>),
    /// Nobody reads the output any more.
    Close(oneshot::Sender<()>),
}

pub struct Waiter {
    pending: Arc<Pending>,
    child: Child,
    orders: mpsc::Receiver<Order>,
    /// To be told when the process is dead.
    waiting: Vec<oneshot::Sender<()>>,
    patience: Option<Instant>,
    /// Somebody can still send orders.
    is_ordered: bool,
    /// A slow call that the terminal has allowed.
    there: Option<JoinHandle<()>>,
}

impl Waiter {
    pub fn new(pending: Arc<Pending>, child: Child, orders: mpsc::Receiver<Order>) -> Self {
        Self {
            pending,
            child,
            orders,
            waiting: Vec::new(),
            patience: None,
            is_ordered: true,
            there: None,
        }
    }

    pub async fn run(mut self) {
        let noise = tokio::spawn(count(self.child.stderr.take()));
        let output = self.read().await;
        let status = self.wait().await;
        let noisy = noise.await.is_ok_and(|count| count > 0);
        let output = String::from_utf8_lossy(&output).into_owned();
        let heard = hear(&output);
        let ended = self.pending.book.now();
        self.pending.ask(|ask| {
            ask.output = output;
            ask.exit = status;
            ask.noisy = noisy;
            ask.ended_at = Some(ended);
        });
        for done in self.waiting.drain(..) {
            // Whoever asked may have given up.
            let _ = done.send(());
        }
        if let Some(there) = self.there.take() {
            let _ = there.await;
        }
        // A decision counts only now, when the process has ended.
        let Heard::Decision(decision) = heard else {
            let old = Arc::downgrade(&self.pending);
            locked(&self.pending.place.left, |left| left.push(old));
            return;
        };
        if self.pending.win(Winner::Hook)
            && let Err(error) = self.pending.take(decision).await
        {
            let text = format!("the pretended agent failed: {error}");
            self.pending.book.find(Finding::fault("runner", None, text));
        }
    }

    async fn read(&mut self) -> Vec<u8> {
        let mut stdout = self.child.stdout.take();
        let mut output = Vec::new();
        let mut buffer = vec![0; 8192];
        // One task owns the child, so what it wrote and when it was ended stay
        // in one order.
        while let Some(pipe) = &mut stdout {
            tokio::select! {
                read = pipe.read(&mut buffer) => match read {
                    Ok(0) | Err(_) => stdout = None,
                    Ok(count) => {
                        if output.is_empty() {
                            self.first_byte().await;
                        }
                        if output.len() < LONGEST_OUTPUT {
                            output.extend_from_slice(&buffer[..count]);
                        }
                    }
                },
                order = self.orders.recv(), if self.is_ordered => match order {
                    Some(Order::Close(done)) => {
                        stdout = None;
                        let _ = done.send(());
                    }
                    order => self.end(order).await,
                },
                () = overdue(self.patience) => self.kill_late(),
            }
        }
        output
    }

    async fn wait(&mut self) -> Option<i32> {
        loop {
            tokio::select! {
                status = self.child.wait() => return status.ok().and_then(|status| status.code()),
                order = self.orders.recv(), if self.is_ordered => match order {
                    Some(Order::Close(done)) => {
                        let _ = done.send(());
                    }
                    order => self.end(order).await,
                },
                () = overdue(self.patience) => self.kill_late(),
            }
        }
    }

    async fn end(&mut self, order: Option<Order>) {
        match order {
            Some(Order::Terminate(done)) => {
                self.waiting.push(done);
                self.patience = Some(Instant::now() + Duration::from_millis(1500));
                if let Some(id) = self.child.id()
                    && terminate(id).await.is_ok()
                {
                    return;
                }
            }
            Some(Order::Kill(done) | Order::Close(done)) => self.waiting.push(done),
            // The run itself is over.
            None => self.is_ordered = false,
        }
        let _ = self.child.start_kill();
    }

    fn kill_late(&mut self) {
        self.patience = None;
        self.pending.book.find(Finding::fault(
            "hook_ignores_sigterm",
            None,
            "a hook went on for 1.5 s after SIGTERM, and the person waited",
        ));
        let _ = self.child.start_kill();
    }
}

async fn overdue(patience: Option<Instant>) {
    match patience {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

impl Waiter {
    /// The contract wants the record on disk before the agent gets the answer,
    /// so the record is read at the very moment the first byte arrives.
    async fn first_byte(&mut self) {
        let pending = self.pending.clone();
        let now = pending.book.now();
        let ids: Vec<String> = pending.book.with(|evidence| {
            let ask = &mut evidence.asks[pending.index];
            ask.output_at = Some(now);
            let question = ask.question.clone();
            evidence
                .episodes
                .iter()
                .filter(|episode| episode.question == question)
                .map(|episode| episode.id.clone())
                .collect()
        });
        // Decided at once; everything about it follows below.
        let is_overtaken = pending.overtaken && pending.win(Winner::Terminal);
        let state = pending.place.state.clone();
        if let Ok((lines, _)) = blocking(move || record::read(&state)).await {
            let committed = lines.iter().any(|line| {
                line.event() == "committed" && ids.iter().any(|id| id == line.text("question"))
            });
            pending.ask(|ask| ask.committed_before_output = Some(committed));
        }
        if is_overtaken {
            pending.ask(|ask| {
                let span = Span {
                    from: now,
                    to: u64::MAX,
                };
                ask.terminal = Some((Terminal::ToolRan, span));
            });
            let overtaking = tokio::spawn({
                let pending = pending.clone();
                async move { pending.overtake(now).await }
            });
            if pending.slow.is_some() {
                // The hook goes on meanwhile and learns nothing of it.
                self.there = Some(overtaking);
            } else {
                let _ = overtaking.await;
            }
        }
        if let Some(trap) = locked(&pending.trap, Option::take) {
            let _ = trap.sprung.send(());
            let _ = tokio::time::timeout(Duration::from_secs(20), trap.go).await;
        }
        let held = pending.book.now() - now;
        pending.ask(|ask| ask.held = held);
    }
}

impl Pending {
    /// Somebody at the terminal was faster, since `now`, and the call runs.
    async fn overtake(&self, now: Micros) {
        let done = async {
            self.begin().await?;
            self.last().await;
            self.ended_there().await
        };
        let done = done.await;
        let to = self.book.now();
        self.ask(|ask| {
            ask.terminal = Some((Terminal::ToolRan, Span { from: now, to }));
            ask.known_by = to;
        });
        if done.is_err() {
            let text = "the pretended agent could not write its transcript";
            self.book.find(Finding::fault("runner", None, text));
        }
    }

    /// Returns when the call has run as long as it has to.
    async fn last(&self) {
        if let Some(slow) = &self.slow {
            slow.notified().await;
        }
    }

    /// The agent follows the hook's decision.
    async fn take(&self, decision: Decision) -> Result<()> {
        let transcript = &self.place.transcript;
        if !decision.allow {
            let words = decision.message.unwrap_or_default();
            self.written();
            return transcript.hook_decided(self.call(), Some(&words)).await;
        }
        self.begin().await?;
        self.last().await;
        self.written();
        transcript.hook_decided(self.call(), None).await?;
        let input = decision
            .updated_input
            .unwrap_or_else(|| self.built.tool_input.clone());
        self.ran(&input).await
    }
}

async fn count(pipe: Option<impl AsyncRead + Unpin>) -> usize {
    let mut buffer = vec![0; 4096];
    let mut total = 0;
    if let Some(mut pipe) = pipe {
        while let Ok(count) = pipe.read(&mut buffer).await {
            if count == 0 {
                break;
            }
            total += count;
        }
    }
    total
}
