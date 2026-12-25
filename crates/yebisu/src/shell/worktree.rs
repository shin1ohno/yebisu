//! New worktree… of a space of the shared layout (herdr-app #1107): a branch
//! in a checkout of its own, with the ignored files `.worktreeinclude`
//! names, opened as a new space. A fixed script on the host does it over the
//! connection's own SSH route (`worktree/new.py`), off the UI thread.
//!
//! `Run` is what runs a script, so a later action on worktrees (open,
//! remove) and the tests use the same way.
use super::{
    herdr2_frame::session::one_line,
    host_menus::MenuScope,
    prompt_sheet::{Ask, Prompt},
};
use crate::app::Smoke;
use gpui::{Context, Window};
use std::sync::Arc;

pub(crate) const NEW: &str = "New worktree…";
const LOST: &str = "The host changed before the worktree was ready";

/// Runs a command on a host and gives its output.
pub(crate) type Run = Arc<dyn Fn(&str, &str) -> Result<Vec<u8>, String> + Send + Sync>;

/// The space a worktree is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    host: String,
    generation: u64,
    folder: String,
}

/// What the host answered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// The checkout, and the files that could not be copied into it.
    Worktree {
        folder: String,
        missing: Vec<String>,
    },
    Refused(String),
}

#[derive(Default)]
pub(crate) struct WorktreeState {
    /// A worktree is being made; one at a time.
    pub(crate) busy: bool,
    /// What runs the script instead of SSH, for tests.
    pub(crate) run: Option<Run>,
}

impl std::fmt::Debug for WorktreeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WorktreeState {{ busy: {} }}", self.busy)
    }
}

/// The folder name for `branch`: its letters and digits, in any script,
/// with a dash for everything between them.
pub(crate) fn folder_name(branch: &str) -> String {
    let words = branch.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_')));
    let words = words.map(|word| word.trim_matches('.'));
    let name = words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if name.is_empty() {
        "branch".to_owned()
    } else {
        name
    }
}

/// The ssh command that makes a worktree of `folder` for `branch`.
pub(crate) fn command(folder: &str, branch: &str) -> String {
    let request = [folder, branch, &folder_name(branch)].join("\0");
    let hex = request.bytes().map(|byte| format!("{byte:02x}"));
    format!(
        "if ! command -v python3 >/dev/null 2>&1; then\n    printf 'error\\000New worktree needs python3 on this host\\000'\n    exit 0\nfi\nexec python3 -I - <<'YEBISU_WORKTREE'\nREQUEST = \"{}\"\n{}\nYEBISU_WORKTREE\n",
        hex.collect::<String>(),
        include_str!("worktree/new.py"),
    )
}

/// The script's answer; a cut or foreign one is a refusal.
pub(crate) fn parse(output: &[u8]) -> Made {
    let fields = output.strip_suffix(b"\0").map(|output| {
        let fields = output.split(|byte| *byte == 0);
        let fields = fields.map(|field| String::from_utf8_lossy(field).into_owned());
        fields.collect::<Vec<_>>()
    });
    match fields.as_deref() {
        Some([ok, folder, missing @ ..])
            if ok == "ok" && folder.starts_with('/') && !folder.contains(char::is_control) =>
        {
            Made::Worktree {
                folder: folder.clone(),
                missing: missing.iter().map(|file| one_line(file)).collect(),
            }
        }
        Some([error, why]) if error == "error" => Made::Refused(one_line(why)),
        _ => Made::Refused("The host gave no answer about the worktree".into()),
    }
}

/// Over the connection's SSH route on iPadOS; nothing elsewhere.
fn ssh() -> Run {
    #[cfg(target_os = "ios")]
    return Arc::new(|host, command| {
        // A large checkout takes its time.
        let limit = std::time::Duration::from_secs(120);
        let done = sheprd_client::run_ssh_command(host, command, limit, 65_536, || false);
        let (exit, output) = done.map_err(|error| error.to_string())?;
        if exit.success() {
            Ok(output)
        } else {
            Err("The host could not make the worktree".into())
        }
    });
    #[cfg(not(target_os = "ios"))]
    Arc::new(|_, _| Err("No SSH here".into()))
}

impl Smoke {
    /// The space `shown` as a worktree's origin, when it has a folder.
    pub(crate) fn worktree_origin(&self, shown: &MenuScope) -> Option<Origin> {
        let space = self.doc_space(shown.space.as_deref()?)?;
        (!space.folder.is_empty()).then(|| Origin {
            host: shown.host.clone(),
            generation: self.terminal.link.generation,
            folder: space.folder,
        })
    }

    pub(crate) fn ask_worktree(
        &mut self,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell.sidebar.long_press = None;
        self.open_prompt(Prompt::new(Ask::Worktree(origin), cx), window, cx);
    }

    fn worktree_here(&self, origin: &Origin) -> bool {
        self.terminal.reconnect.target == origin.host
            && self.terminal.link.generation == origin.generation
            && self.terminal.live.connected
    }

    /// Makes the worktree in the background, then opens it as a space.
    pub(crate) fn make_worktree(
        &mut self,
        origin: Origin,
        branch: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if branch.is_empty() {
            return Err("Write a branch".into());
        }
        if self.shell.worktree.busy {
            return Err("Another worktree is being made".into());
        }
        if !self.worktree_here(&origin) {
            return Err(LOST.into());
        }
        self.shell.worktree.busy = true;
        self.terminal.live.status = format!("Making a worktree for {}…", one_line(branch));
        let run = self.shell.worktree.run.clone().unwrap_or_else(ssh);
        let command = command(&origin.folder, branch);
        let host = origin.host.clone();
        let work = cx
            .background_executor()
            .spawn(async move { run(&host, &command) });
        cx.spawn(async move |weak, cx| {
            let answer = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.shell.worktree.busy = false;
                let made = match answer {
                    Ok(output) => parse(&output),
                    Err(why) => Made::Refused(why),
                };
                this.worktree_made(&origin, made);
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn worktree_made(&mut self, origin: &Origin, made: Made) {
        let (folder, missing) = match made {
            Made::Worktree { folder, missing } => (folder, missing),
            Made::Refused(why) => return self.notifications.set_status(why),
        };
        if !self.worktree_here(origin) {
            // It is there all the same, for a space opened later.
            return self.notifications.set_status(format!("{LOST}: {folder}"));
        }
        self.core_command(crate::core::Command::NewDocSpaceIn(folder));
        if !missing.is_empty() {
            let files = one_line(&missing.join(", "));
            let note = format!("The worktree is ready, but not copied: {files}");
            self.notifications.set_status(note);
        }
    }
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
mod tests;
