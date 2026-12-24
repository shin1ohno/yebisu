//! A pretended Claude Code: starts the hook program as a child, writes the
//! event to it and keeps every byte that comes back. These bytes are the truth
//! about what the agent received.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::blocking::blocking;
use crate::book::Book;
use crate::evidence::{AskFacts, Finding, Span};
use crate::program::Launcher;
use crate::prompts::{Built, Heard, hear, permission_request, post_tool_use};
use crate::record;
use crate::schedule::Terminal;
use crate::{Error, Result};

const LONGEST_OUTPUT: usize = 256 * 1024;

pub struct Place {
    pub launcher: Launcher,
    pub hook: Vec<String>,
    pub state: PathBuf,
    /// Directory of this agent.
    pub directory: PathBuf,
    pub session: String,
}

pub struct Agent {
    pub place: Arc<Place>,
    pub built: Built,
    index: usize,
    orders: mpsc::Sender<Terminal>,
    slow: bool,
    /// Lets a slow report go.
    release: Arc<Notify>,
    task: JoinHandle<()>,
}

pub struct Named<'a> {
    pub question: &'a str,
    pub agent: &'a str,
    pub mark: &'a str,
    pub slow_report: bool,
}

impl Agent {
    /// Starts the hook of one permission request.
    pub async fn ask(
        place: Arc<Place>,
        built: Built,
        named: Named<'_>,
        book: Arc<Book>,
    ) -> Result<Self> {
        if let Some((path, content)) = &built.file {
            write_file(Path::new(path), content).await?;
        }
        let event = permission_request(&built, &place.session, &place.directory);
        let index = book.with(|evidence| {
            evidence.marks.push(named.mark.to_owned());
            evidence.asks.push(AskFacts {
                question: named.question.to_owned(),
                agent: named.agent.to_owned(),
                mark: named.mark.to_owned(),
                tool_name: built.tool_name.clone(),
                tool_input: built.tool_input.clone(),
                asked: 0,
                output: String::new(),
                output_at: None,
                ended_at: None,
                exit: None,
                noisy: false,
                terminal: None,
                committed_before_output: None,
                tool_ran: None,
                swept: false,
            });
            evidence.asks.len() - 1
        });
        let mut child = hook(&place)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|source| Error::Start {
                what: "the hook",
                source,
            })?;
        let asked = book.now();
        book.with(|evidence| evidence.asks[index].asked = asked);
        feed(&mut child, &event).await?;
        let (orders, inbox) = mpsc::channel(4);
        let release = Arc::new(Notify::new());
        let waiter = Waiter {
            place: place.clone(),
            built: built.clone(),
            index,
            book,
            release: named.slow_report.then(|| release.clone()),
        };
        let task = tokio::spawn(waiter.run(child, inbox));
        Ok(Self {
            place,
            built,
            index,
            orders,
            slow: named.slow_report,
            release,
            task,
        })
    }

    pub fn index(&self) -> usize {
        self.index
    }

    /// The person at the terminal acts; returns when the agent's side is done.
    pub async fn at_terminal(&self, how: Terminal) -> Result<()> {
        match how {
            Terminal::Kill | Terminal::Close => {
                // An agent that has its answer already is not there any more;
                // the terminal was too late then.
                let _ = self.orders.send(how).await;
                Ok(())
            }
            Terminal::ToolRan => {
                let Built {
                    tool_name,
                    tool_input,
                    ..
                } = &self.built;
                let Place {
                    session, directory, ..
                } = &*self.place;
                let event = post_tool_use(tool_name, tool_input, session, directory, "terminal");
                report(&self.place, &event).await.map(|_| ())
            }
            Terminal::NewPrompt => {
                let event = crate::prompts::new_prompt(&self.place.session, &self.place.directory);
                report(&self.place, &event).await.map(|_| ())
            }
        }
    }

    /// A slow report goes out, now or as soon as it is due.
    pub fn report_now(&self) {
        self.release.notify_one();
    }

    pub fn is_slow(&self) -> bool {
        self.slow
    }

    /// It has its answer, but has not yet reported the tool.
    pub fn is_answered(&self, book: &Book) -> bool {
        !self.has_ended() && book.with(|evidence| evidence.asks[self.index].output_at.is_some())
    }

    pub fn has_ended(&self) -> bool {
        self.task.is_finished()
    }

    /// Ends the agent if it still waits.
    pub async fn sweep(self, book: &Book) {
        self.report_now();
        let waits = book.with(|evidence| {
            let ask = &mut evidence.asks[self.index];
            ask.swept = ask.ended_at.is_none();
            ask.swept
        });
        if waits {
            // The task may end by itself at this moment; both are fine.
            let _ = self.orders.send(Terminal::Kill).await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), self.task).await;
    }
}

fn hook(place: &Place) -> Command {
    let mut command = place.launcher.command(&place.hook);
    command.current_dir(&place.directory);
    command
}

async fn feed(child: &mut tokio::process::Child, event: &Value) -> Result<()> {
    let Some(mut input) = child.stdin.take() else {
        return Err(Error::Task);
    };
    // A hook that ends without reading is judged by its output, not here.
    let _ = input.write_all(event.to_string().as_bytes()).await;
    let _ = input.shutdown().await;
    Ok(())
}

/// Runs a hook event that must return at once and say nothing. Returns whether
/// it did.
pub async fn report(place: &Place, event: &Value) -> Result<bool> {
    let mut child = hook(place)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::Start {
            what: "the hook",
            source,
        })?;
    feed(&mut child, event).await?;
    let output = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output()).await;
    Ok(matches!(output, Ok(Ok(output)) if output.status.success() && output.stdout.is_empty()))
}

struct Waiter {
    place: Arc<Place>,
    built: Built,
    index: usize,
    book: Arc<Book>,
    release: Option<Arc<Notify>>,
}

impl Waiter {
    async fn run(self, mut child: tokio::process::Child, mut orders: mpsc::Receiver<Terminal>) {
        let mut stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let noise = tokio::spawn(read_some(stderr));
        let mut output = Vec::new();
        let mut buffer = vec![0; 8192];
        let mut killed = false;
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
                order = orders.recv() => match order {
                    Some(Terminal::Close) => stdout = None,
                    Some(_) | None => {
                        killed = true;
                        let _ = child.start_kill();
                    }
                },
            }
        }
        let status = loop {
            tokio::select! {
                status = child.wait() => break status.ok(),
                order = orders.recv(), if !killed => {
                    if order != Some(Terminal::Close) {
                        killed = true;
                        let _ = child.start_kill();
                    }
                }
            }
        };
        let noisy = noise.await.is_ok_and(|count| count > 0);
        let output = String::from_utf8_lossy(&output).into_owned();
        let heard = hear(&output);
        self.book.with(|evidence| {
            let ask = &mut evidence.asks[self.index];
            ask.output = output;
            ask.exit = status.and_then(|status| status.code());
            ask.noisy = noisy;
        });
        let ended = self.book.now();
        self.book
            .with(|evidence| evidence.asks[self.index].ended_at = Some(ended));
        if matches!(heard, Heard::Decision(decision) if decision.allow) {
            if let Some(release) = &self.release {
                release.notified().await;
            }
            self.work().await;
        }
    }

    /// The contract wants the record on disk before the agent gets the answer,
    /// so the record is read at the very moment the first byte arrives.
    async fn first_byte(&self) {
        let now = self.book.now();
        let ids: Vec<String> = self.book.with(|evidence| {
            let ask = &mut evidence.asks[self.index];
            ask.output_at = Some(now);
            let question = ask.question.clone();
            evidence
                .episodes
                .iter()
                .filter(|episode| episode.question == question)
                .map(|episode| episode.id.clone())
                .collect()
        });
        let state = self.place.state.clone();
        let Ok((lines, _)) = blocking(move || record::read(&state)).await else {
            return;
        };
        let committed = lines.iter().any(|line| {
            line.event() == "committed" && ids.iter().any(|id| id == line.text("question"))
        });
        self.book.with(|evidence| {
            evidence.asks[self.index].committed_before_output = Some(committed);
        });
    }

    /// An allowed tool runs and Claude Code reports it: the sign that the
    /// agent works again.
    async fn work(&self) {
        let Place {
            session, directory, ..
        } = &*self.place;
        let event = post_tool_use(
            &self.built.tool_name,
            &self.built.tool_input,
            session,
            directory,
            &self.index.to_string(),
        );
        let from = self.book.now();
        let quiet = report(&self.place, &event).await.unwrap_or(false);
        let to = self.book.now();
        self.book.with(|evidence| {
            let question = evidence.asks[self.index].question.clone();
            evidence.asks[self.index].tool_ran = Some(Span { from, to });
            if !quiet {
                evidence.findings.push(Finding::fault(
                    "hook_not_quiet",
                    Some(&question),
                    "a PostToolUse hook failed, hung or wrote to stdout",
                ));
            }
        });
    }
}

async fn read_some(pipe: Option<impl AsyncRead + Unpin>) -> usize {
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

async fn write_file(path: &Path, content: &str) -> Result<()> {
    tokio::fs::write(path, content)
        .await
        .map_err(|source| Error::File {
            action: "write",
            path: path.to_owned(),
            source,
        })
}
