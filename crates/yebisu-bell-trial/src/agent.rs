//! A pretended Claude Code: starts the hook program as a child, writes the
//! event to it and keeps every byte that comes back. Like the real one it takes
//! the first decision it gets, the hook's or the terminal's, and writes into its
//! transcript whose it was. What it took is the truth about every answer; that
//! the hook printed something is not.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncWriteExt as _;
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::book::Book;
use crate::evidence::{AskFacts, Finding, Span, Winner, Won};
use crate::program::Launcher;
use crate::prompts::{Built, Session};
use crate::schedule::Terminal;
use crate::transcript::{Call, Transcript};
use crate::wire::frame::{hex, uuid};
use crate::wire::keys::random;
use crate::world::locked;
use crate::{Error, Result};

mod waiter;

use waiter::{Order, Waiter};

/// The session of one agent and where it runs.
pub struct Place {
    pub launcher: Launcher,
    pub hook: Vec<String>,
    pub state: PathBuf,
    /// Directory of this agent.
    pub directory: PathBuf,
    pub session: String,
    pub transcript: Transcript,
    prompt: Mutex<String>,
    /// Calls whose hook has left without a decision: their dialogs are still
    /// open at the terminal.
    left: Mutex<Vec<Weak<Pending>>>,
}

impl Place {
    pub fn new(
        launcher: Launcher,
        hook: Vec<String>,
        state: PathBuf,
        directory: PathBuf,
    ) -> Result<Self> {
        let session = uuid(&random()?);
        Ok(Self {
            launcher,
            hook,
            state,
            transcript: Transcript::new(&directory, &session),
            directory,
            session,
            prompt: Mutex::new(uuid(&random()?)),
            left: Mutex::default(),
        })
    }

    /// An agent asks for a call that it has already asked for only when somebody
    /// has refused that one meanwhile. Two equal open calls cannot be told apart
    /// by their hooks, and no program could say which of them is over.
    async fn give_up(&self, next: &Built) -> Result<()> {
        let left = locked(&self.left, std::mem::take);
        let (equal, others): (Vec<_>, Vec<_>) = left
            .iter()
            .filter_map(Weak::upgrade)
            .partition(|old| old.built.is_same_call(next));
        locked(&self.left, |left| {
            left.extend(others.iter().map(Arc::downgrade));
        });
        for old in equal {
            if old.win(Winner::Terminal) {
                self.transcript.person_refused(old.call()).await?;
                old.written();
            }
        }
        Ok(())
    }

    pub fn session<'a>(&'a self, prompt: &'a str) -> Session<'a> {
        Session {
            id: &self.session,
            prompt,
            transcript: self.transcript.path(),
            directory: &self.directory,
        }
    }

    pub fn prompt(&self) -> String {
        locked(&self.prompt, |prompt| prompt.clone())
    }

    fn hook(&self) -> Command {
        let mut command = self.launcher.command(&self.hook);
        command
            .current_dir(&self.directory)
            // As in a terminal: `sdk-cli` here would mean `claude -p`, which is
            // never held.
            .env("CLAUDE_CODE_ENTRYPOINT", "cli")
            .env("CLAUDE_PROJECT_DIR", &self.directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs a hook event that must return at once and say nothing.
    pub async fn report(&self, event: &Value, book: &Book) -> Result<()> {
        let mut child = self.hook().spawn().map_err(hook_failed)?;
        feed(&mut child, event).await?;
        let output = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output()).await;
        let quiet = matches!(output, Ok(Ok(output))
            if output.status.success() && output.stdout.is_empty());
        if !quiet {
            let name = event["hook_event_name"].as_str().unwrap_or_default();
            let text = format!("a {name} hook failed, hung or wrote to stdout");
            book.find(Finding::fault("hook_not_quiet", None, text));
        }
        Ok(())
    }

    /// The person types while a dialog may still be open.
    pub async fn new_prompt(&self, book: &Book) -> Result<()> {
        let fresh = uuid(&random()?);
        locked(&self.prompt, |prompt| prompt.clone_from(&fresh));
        self.report(&self.session(&fresh).new_prompt(), book).await
    }
}

fn hook_failed(source: std::io::Error) -> Error {
    Error::Start {
        what: "the hook",
        source,
    }
}

async fn feed(child: &mut Child, event: &Value) -> Result<()> {
    let Some(mut input) = child.stdin.take() else {
        return Err(Error::Task);
    };
    // A hook that ends without reading is judged by its output, not here.
    let _ = input.write_all(event.to_string().as_bytes()).await;
    let _ = input.shutdown().await;
    Ok(())
}

/// Stops the agent at the first byte of the hook's output until it may go on.
pub struct Trap {
    pub sprung: oneshot::Sender<()>,
    pub go: oneshot::Receiver<()>,
}

/// One tool call that waits for a decision.
struct Pending {
    place: Arc<Place>,
    built: Built,
    call: String,
    prompt: String,
    index: usize,
    book: Arc<Book>,
    overtaken: bool,
    /// The tool runs until this is notified.
    slow: Option<Arc<Notify>>,
    trap: Mutex<Option<Trap>>,
}

impl Pending {
    fn call(&self) -> Call<'_> {
        Call {
            id: &self.call,
            tool: &self.built.tool_name,
            input: &self.built.tool_input,
        }
    }

    fn ask<R>(&self, change: impl FnOnce(&mut AskFacts) -> R) -> R {
        self.book
            .with(|evidence| change(&mut evidence.asks[self.index]))
    }

    /// The first decision counts, and there is no second one.
    fn win(&self, by: Winner) -> bool {
        self.ask(|ask| {
            let is_first = ask.won.is_none();
            if is_first {
                let at = self.book.now();
                ask.won = Some(Won {
                    by,
                    at,
                    written: None,
                });
            }
            is_first
        })
    }

    /// Called just before the lines are written: a program may read them sooner
    /// than this task goes on.
    fn written(&self) {
        let now = self.book.now();
        self.ask(|ask| {
            if let Some(won) = &mut ask.won {
                won.written = Some(now);
            }
        });
    }

    /// The tool has run: this is the sign that the agent works again.
    async fn ran(&self, input: &Value) -> Result<()> {
        let session = self.place.session(&self.prompt);
        let event = session.post_tool_use(&self.built.tool_name, input, &self.call);
        let from = self.book.now();
        self.place.report(&event, &self.book).await?;
        let to = self.book.now();
        self.ask(|ask| ask.tool_ran = Some(Span { from, to }));
        Ok(())
    }

    /// The call begins to run. Noted just before the line is written.
    async fn begin(&self) -> Result<()> {
        let now = self.book.now();
        self.ask(|ask| ask.begun = Some(now));
        self.place.transcript.started(self.call()).await
    }

    /// The call ends that somebody at the terminal had allowed.
    async fn ended_there(&self) -> Result<()> {
        self.written();
        self.place.transcript.person_allowed(self.call()).await?;
        self.ran(&self.built.tool_input).await
    }
}

pub struct Agent {
    pub place: Arc<Place>,
    pending: Arc<Pending>,
    orders: mpsc::Sender<Order>,
    task: JoinHandle<()>,
}

pub struct Named<'a> {
    pub question: &'a str,
    pub agent: &'a str,
    pub mark: &'a str,
    pub slow: bool,
    pub overtaken: bool,
    pub linked: bool,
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
        let call = format!("toolu_{}", hex(&random::<12>()?));
        let index = book.with(|evidence| {
            evidence.marks.push(named.mark.to_owned());
            evidence.asks.push(AskFacts {
                question: named.question.to_owned(),
                agent: named.agent.to_owned(),
                mark: named.mark.to_owned(),
                place: name_of(&place.directory),
                tool_name: built.tool_name.clone(),
                tool_input: built.tool_input.clone(),
                suggestions: built.suggestions.clone(),
                called: 0,
                asked: 0,
                output: String::new(),
                output_at: None,
                held: 0,
                ended_at: None,
                exit: None,
                noisy: false,
                terminal: None,
                known_by: 0,
                won: None,
                begun: None,
                committed_before_output: None,
                tool_ran: None,
                swept: None,
                linked: named.linked,
                turn: false,
            });
            evidence.asks.len() - 1
        });
        let pending = Arc::new(Pending {
            prompt: place.prompt(),
            place: place.clone(),
            built,
            call,
            index,
            book,
            overtaken: named.overtaken,
            slow: named.slow.then(Arc::default),
            trap: Mutex::default(),
        });
        place.give_up(&pending.built).await?;
        let session = place.session(&pending.prompt);
        place.transcript.wants(pending.call()).await?;
        let called = pending.book.now();
        pending.ask(|ask| (ask.called, ask.asked) = (called, called));
        let event = session.pre_tool_use(&pending.built, &pending.call);
        place.report(&event, &pending.book).await?;
        let mut child = place.hook().spawn().map_err(hook_failed)?;
        let asked = pending.book.now();
        pending.ask(|ask| ask.asked = asked);
        feed(&mut child, &session.permission_request(&pending.built)).await?;
        let (orders, inbox) = mpsc::channel(4);
        let task = tokio::spawn(Waiter::new(pending.clone(), child, inbox).run());
        Ok(Self {
            place,
            pending,
            orders,
            task,
        })
    }

    pub fn index(&self) -> usize {
        self.pending.index
    }

    /// The person at the terminal acts; returns when the agent's side is done.
    /// False when it was too late for that.
    pub async fn at_terminal(&self, how: Terminal) -> Result<bool> {
        let pending = &self.pending;
        let winner = if how == Terminal::Close {
            Winner::Nobody
        } else {
            Winner::Terminal
        };
        if how == Terminal::NewPrompt || !pending.win(winner) {
            return Ok(false);
        }
        match how {
            Terminal::ToolRan => {
                pending.begin().await?;
                pending.ended_there().await?;
            }
            Terminal::Started => pending.begin().await?,
            Terminal::Refuse => {
                self.order(Order::Terminate).await;
                pending
                    .place
                    .transcript
                    .person_refused(pending.call())
                    .await?;
                let event = pending.place.session(&pending.prompt).interrupt();
                pending.place.report(&event, &pending.book).await?;
            }
            Terminal::Kill => {
                self.order(Order::Kill).await;
                // Claude Code ends no question without writing down what became
                // of its call; an open one would be mixed up with equal ones.
                pending
                    .place
                    .transcript
                    .person_refused(pending.call())
                    .await?;
                pending.written();
            }
            Terminal::Close => self.order(Order::Close).await,
            Terminal::NewPrompt => {}
        }
        Ok(true)
    }

    async fn order(&self, make: impl FnOnce(oneshot::Sender<()>) -> Order) {
        let (done, finished) = oneshot::channel();
        // A hook that has ended by itself needs no order.
        if self.orders.send(make(done)).await.is_ok() {
            let _ = finished.await;
        }
    }

    pub fn trap(&self, trap: Trap) {
        locked(&self.pending.trap, |place| *place = Some(trap));
    }

    /// A slow tool ends, now or as soon as it was allowed.
    pub fn report_now(&self) {
        if let Some(slow) = &self.pending.slow {
            slow.notify_one();
        }
    }

    pub fn is_slow(&self) -> bool {
        self.pending.slow.is_some()
    }

    /// It has its answer, but has not yet reported the tool.
    pub fn is_answered(&self) -> bool {
        !self.has_ended() && self.pending.ask(|ask| ask.output_at.is_some())
    }

    pub fn has_ended(&self) -> bool {
        self.task.is_finished()
    }

    /// Ends the agent if it still waits.
    pub async fn sweep(self) {
        self.report_now();
        let now = self.pending.book.now();
        let waits = self.pending.ask(|ask| {
            ask.swept = ask.ended_at.is_none().then_some(now);
            ask.swept.is_some()
        });
        if waits {
            // The hook may end by itself at this moment; both are fine.
            self.order(Order::Kill).await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), self.task).await;
    }
}

pub fn name_of(directory: &Path) -> String {
    directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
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
