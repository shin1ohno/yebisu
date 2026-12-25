//! New worktree… of a space of the shared layout (herdr-app #1107): a branch
//! in a checkout of its own, with the ignored files `.worktreeinclude`
//! names, opened as a new space. A fixed script on the host does it over the
//! connection's own SSH route (`worktree/new.py`), off the UI thread.
//!
//! The sheet first asks the host what it would make, which changes nothing,
//! and shows the command and the folder. Only the sheet's button makes it,
//! once: an answer that is lost, or late after a reconnect, is told and
//! never asked again.
//!
//! `Run` is what runs a script, so a later action on worktrees (open,
//! remove) and the tests use the same way.
use super::{
    herdr2_frame::session::one_line,
    host_menus::MenuScope,
    prompt_sheet::{Ask, Plan, Prompt},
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

/// What the button would make, as the host said and the sheet shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub(crate) branch: String,
    main: String,
    pub(crate) folder: String,
    /// The branch is there already; a new one is made otherwise.
    known: bool,
}

impl Planned {
    /// The command the host runs for it.
    pub(crate) fn line(&self) -> String {
        let (branch, folder) = (self.branch.as_str(), self.folder.as_str());
        let mut words = vec!["git", "-C", &self.main, "worktree", "add"];
        if self.known {
            words.extend([folder, branch]);
        } else {
            words.extend(["-b", branch, folder]);
        }
        crate::core::line(&words.into_iter().map(str::to_owned).collect::<Vec<_>>())
    }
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
    /// Counts the questions of the sheet, so a late answer is dropped.
    asked: u64,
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

/// The ssh command that asks what a worktree of `folder` for `branch` would
/// be; with that answer as `planned`, the one that makes it.
pub(crate) fn command(folder: &str, branch: &str, planned: Option<&Planned>) -> String {
    let name = folder_name(branch);
    let mut request = vec![folder, branch, &name];
    if let Some(planned) = planned {
        let known = if planned.known { "known" } else { "new" };
        request.extend([planned.main.as_str(), &planned.folder, known]);
    }
    let request = request.join("\0");
    let hex = request.bytes().map(|byte| format!("{byte:02x}"));
    format!(
        "if ! command -v python3 >/dev/null 2>&1; then\n    printf 'error\\000New worktree needs python3 on this host\\000'\n    exit 0\nfi\nexec python3 -I - <<'YEBISU_WORKTREE'\nREQUEST = \"{}\"\n{}\nYEBISU_WORKTREE\n",
        hex.collect::<String>(),
        include_str!("worktree/new.py"),
    )
}

fn fields(output: &[u8]) -> Option<Vec<String>> {
    let fields = output.strip_suffix(b"\0")?.split(|byte| *byte == 0);
    let fields = fields.map(|field| String::from_utf8_lossy(field).into_owned());
    Some(fields.collect())
}

/// A folder that reads on the sheet as what it is: whole, on one line and
/// in its own order.
fn shown_whole(folder: &str) -> bool {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{fffd}' | '\u{061c}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    folder.starts_with('/') && !folder.contains(hidden)
}

/// The host's answer about `branch`, before anything is made.
pub(crate) fn parse_plan(output: &[u8], branch: &str) -> Result<Planned, String> {
    match fields(output).as_deref() {
        Some([plan, main, folder, known]) if plan == "plan" => {
            if !shown_whole(main) || !shown_whole(folder) || !shown_whole(&format!("/{branch}")) {
                return Err("A name here cannot be shown whole; nothing was made".into());
            }
            Ok(Planned {
                branch: branch.to_owned(),
                main: main.clone(),
                folder: folder.clone(),
                known: known == "known",
            })
        }
        Some([error, why]) if error == "error" => Err(one_line(why)),
        _ => Err("The host gave no answer about the worktree".into()),
    }
}

/// The script's answer; a cut or foreign one is a refusal.
pub(crate) fn parse(output: &[u8]) -> Made {
    match fields(output).as_deref() {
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

    /// Return in the sheet, or its button: asks the host about the typed
    /// branch. Only the button makes what is then shown.
    pub(crate) fn submit_worktree(
        &mut self,
        button: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = &mut self.shell.prompt else {
            return;
        };
        let Some(origin) = prompt.origin().cloned() else {
            return;
        };
        prompt.error = None;
        let branch = prompt.typed(0, cx);
        let result = match prompt.planned(cx).cloned() {
            Some(_) if !button => Ok(()),
            Some(planned) => {
                let made = self.make_worktree(origin, planned, cx);
                if made.is_ok() {
                    self.close_prompt(window, cx);
                }
                made
            }
            None => self.plan_worktree(origin, branch, cx),
        };
        if let (Err(why), Some(prompt)) = (result, &mut self.shell.prompt) {
            prompt.error = Some(why);
        }
        cx.notify();
    }

    /// Asks the host what it would make; nothing changes there.
    fn plan_worktree(
        &mut self,
        origin: Origin,
        branch: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if branch.is_empty() {
            return Err("Write a branch".into());
        }
        if !self.worktree_here(&origin) {
            return Err(LOST.into());
        }
        let state = &mut self.shell.worktree;
        state.asked = state.asked.wrapping_add(1);
        let asked = state.asked;
        let run = state.run.clone().unwrap_or_else(ssh);
        if let Some(prompt) = &mut self.shell.prompt {
            prompt.plan = Plan::Asked(asked);
        }
        let command = command(&origin.folder, &branch, None);
        let work = cx
            .background_executor()
            .spawn(async move { run(&origin.host, &command) });
        cx.spawn(async move |weak, cx| {
            let answer = work.await;
            let _ = weak.update(cx, |this, cx| {
                let prompt = this.shell.prompt.as_mut();
                let Some(prompt) = prompt.filter(|prompt| prompt.plan == Plan::Asked(asked)) else {
                    return;
                };
                match answer.and_then(|output| parse_plan(&output, &branch)) {
                    Ok(planned) => prompt.plan = Plan::Shown(planned),
                    Err(why) => {
                        prompt.plan = Plan::None;
                        prompt.error = Some(why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    /// Makes the worktree the sheet shows in the background, once, then
    /// opens it as a space.
    fn make_worktree(
        &mut self,
        origin: Origin,
        planned: Planned,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.shell.worktree.busy {
            return Err("Another worktree is being made".into());
        }
        if !self.worktree_here(&origin) {
            return Err(LOST.into());
        }
        self.shell.worktree.busy = true;
        self.terminal.live.status = format!("Making a worktree for {}…", one_line(&planned.branch));
        let run = self.shell.worktree.run.clone().unwrap_or_else(ssh);
        let command = command(&origin.folder, &planned.branch, Some(&planned));
        let host = origin.host.clone();
        let work = cx
            .background_executor()
            .spawn(async move { run(&host, &command) });
        cx.spawn(async move |weak, cx| {
            let answer = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.shell.worktree.busy = false;
                let made = match answer {
                    // Only what was shown is opened.
                    Ok(output) => match parse(&output) {
                        Made::Worktree { folder, .. } if folder != planned.folder => {
                            Made::Refused("The host made another folder than the one shown".into())
                        }
                        made => made,
                    },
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
        let open = crate::core::Command::NewDocSpaceIn(folder.clone());
        if let Err(error) = self.try_core_command(open) {
            let note = format!("The worktree is ready in {folder}, but no space opened: {error}");
            return self.notifications.set_status(note);
        }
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
