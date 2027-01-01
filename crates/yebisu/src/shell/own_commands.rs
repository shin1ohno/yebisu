//! The person's own rows of the + menu and of a space's menu (herdr-app
//! #1596): a name and a command, kept in a file of the iPad. The file is
//! read and written off the UI thread; an entry that makes no sense is
//! left out, and a file that cannot be read is never written over.
use crate::{Error, Result, app::Smoke, shell::herdr2_frame::session::one_line};
use gpui::Context;
use serde_json::{Value, json};
use std::{
    io::Read as _,
    path::{Path, PathBuf},
};

const FILE: &str = "yebisu-commands.json";
const PENDING: &str = "yebisu-commands.pending";
const MAX_FILE: u64 = 64 * 1024;
/// The most rows kept.
const MOST: usize = 50;

/// The menu a row is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Menu {
    #[default]
    New,
    Space,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnCommand {
    pub(crate) menu: Menu,
    pub(crate) name: String,
    pub(crate) argv: Vec<String>,
}

impl OwnCommand {
    /// A row with a name to show and a program to run, or `None`.
    pub(crate) fn new(menu: Menu, name: &str, argv: Vec<String>) -> Option<Self> {
        let name = one_line(name);
        let runs = argv.first().is_some_and(|program| !program.is_empty());
        (runs && !name.is_empty()).then_some(Self { menu, name, argv })
    }

    fn read(value: &Value) -> Option<Self> {
        let menu = match value["menu"].as_str()? {
            "new" => Menu::New,
            "space" => Menu::Space,
            _ => return None,
        };
        let argv = value["argv"].as_array()?.iter();
        let argv = argv.map(|word| Some(word.as_str()?.to_owned()));
        Self::new(menu, value["name"].as_str()?, argv.collect::<Option<_>>()?)
    }

    fn json(&self) -> Value {
        let menu = match self.menu {
            Menu::New => "new",
            Menu::Space => "space",
        };
        json!({"menu": menu, "name": self.name, "argv": self.argv})
    }
}

/// The rows of a file's `entries`, without the ones that make no sense.
pub(crate) fn read(entries: &Value) -> Vec<OwnCommand> {
    let entries = entries.as_array().into_iter().flatten();
    entries.filter_map(OwnCommand::read).take(MOST).collect()
}

fn load(root: &Path) -> Result<Vec<OwnCommand>> {
    let file = match std::fs::File::open(root.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    let value: Option<Value> = serde_json::from_slice(&bytes).ok();
    let value = value.filter(|value| value["version"] == 1 && value["commands"].is_array());
    let value = value.ok_or_else(|| Error::Settings(UNREAD.into()))?;
    Ok(read(&value["commands"]))
}

fn save(root: &Path, commands: &[OwnCommand]) -> Result<()> {
    let commands = commands.iter().map(OwnCommand::json).collect::<Vec<_>>();
    let bytes = json!({"version": 1, "commands": commands}).to_string();
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::Settings("Too many commands of your own".into()));
    }
    let written = crate::persist::write_atomic(root, FILE, PENDING, bytes.as_bytes());
    Ok(written?)
}

const UNREAD: &str = "Your own commands could not be read";

#[derive(Debug, Default)]
pub(crate) struct Store {
    commands: Vec<OwnCommand>,
    revision: u64,
    saved: u64,
    file: File,
}

#[derive(Debug, Default)]
enum File {
    #[default]
    Unopened,
    Loading,
    Ready {
        root: PathBuf,
        writing: bool,
    },
    Unavailable,
}

impl Store {
    pub(crate) fn all(&self) -> &[OwnCommand] {
        &self.commands
    }

    #[cfg(test)]
    pub(crate) fn fill(&mut self, commands: Vec<OwnCommand>) {
        self.commands = commands;
    }

    /// The rows of `menu` with their places among all.
    pub(crate) fn of(&self, menu: Menu) -> impl Iterator<Item = (usize, &OwnCommand)> {
        let commands = self.commands.iter().enumerate();
        commands.filter(move |(_, command)| command.menu == menu)
    }

    /// Puts `command` at `place`, or last; `None` takes that row away.
    fn put(&mut self, place: Option<usize>, command: Option<OwnCommand>) -> bool {
        let place = place.filter(|place| *place < self.commands.len());
        match (place, command) {
            (Some(place), Some(command)) => self.commands[place] = command,
            (Some(place), None) => {
                self.commands.remove(place);
            }
            (None, Some(command)) if self.commands.len() < MOST => self.commands.push(command),
            (None, _) => return false,
        }
        self.revision += 1;
        true
    }
}

/// Where the file is; host tests set their own.
fn root() -> Option<PathBuf> {
    #[cfg(not(target_os = "ios"))]
    return None;
    #[cfg(target_os = "ios")]
    sheprd_client::local_path::state_dir()
}

impl Smoke {
    /// Reads the file once; the menus call it as they open.
    pub(crate) fn open_own_commands(&mut self, cx: &mut Context<Self>) {
        self.open_own_commands_in(root(), cx);
    }

    pub(crate) fn open_own_commands_in(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        let store = &mut self.shell.own_commands;
        let (File::Unopened, Some(root)) = (&store.file, root) else {
            return;
        };
        store.file = File::Loading;
        let path = root.clone();
        let read = cx.background_executor().spawn(async move { load(&path) });
        cx.spawn(async move |weak, cx| {
            let result = read.await;
            let _ = weak.update(cx, |this, cx| {
                let store = &mut this.shell.own_commands;
                match result {
                    Ok(commands) => {
                        store.commands = commands;
                        store.file = File::Ready {
                            root,
                            writing: false,
                        };
                    }
                    Err(error) => {
                        store.file = File::Unavailable;
                        this.terminal.live.status = error.to_string();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Changes the row at `place` (a new one without a place), or takes it
    /// away, and saves. False when there is no room or no readable file.
    pub(crate) fn put_own_command(
        &mut self,
        place: Option<usize>,
        command: Option<OwnCommand>,
        cx: &mut Context<Self>,
    ) -> bool {
        let store = &mut self.shell.own_commands;
        if !matches!(store.file, File::Ready { .. }) || !store.put(place, command) {
            return false;
        }
        self.save_own_commands(cx);
        cx.notify();
        true
    }

    /// One write at a time; the last change is the one the file ends with.
    fn save_own_commands(&mut self, cx: &mut Context<Self>) {
        let store = &mut self.shell.own_commands;
        let (revision, commands) = (store.revision, store.commands.clone());
        let File::Ready { root, writing } = &mut store.file else {
            return;
        };
        if *writing || store.saved == revision {
            return;
        }
        *writing = true;
        let root = root.clone();
        let write = cx
            .background_executor()
            .spawn(async move { save(&root, &commands) });
        cx.spawn(async move |weak, cx| {
            let result = write.await;
            let _ = weak.update(cx, |this, cx| {
                if let File::Ready { writing, .. } = &mut this.shell.own_commands.file {
                    *writing = false;
                }
                this.shell.own_commands.saved = revision;
                if let Err(error) = result {
                    this.terminal.live.status = error.to_string();
                }
                this.save_own_commands(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "own_commands_tests.rs"]
mod tests;
