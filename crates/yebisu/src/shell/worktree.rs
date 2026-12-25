//! New worktree… of a space (herdr-app #1107): a branch
//! in a checkout of its own, with the ignored files `.worktreeinclude`
//! names, opened as a new space. A fixed script on the host does it over the
//! connection's own SSH route (`worktree/new.py`), off the UI thread.
//!
//! The sheet first asks the host what it would make, which changes nothing,
//! and shows the command and the folder. Only the sheet's button makes it,
//! once: an answer that is lost, or late after a reconnect, is told and
//! never asked again.
//!
//! The checkout goes where the host says (herdr-app #855): Herdr 1's
//! `[worktrees] directory`, or `worktrees.directory` of herdr-app's
//! settings, else `~/.herdr/worktrees`. Herdr 1 makes its own worktrees. A
//! later action on worktrees (open, remove) finds the parts here: `Origin`,
//! `host_script.rs` and `folder_name`.
use super::{
    herdr2_frame::session::one_line,
    host_menus::MenuScope,
    host_script::{Run, Script},
    prompt_sheet::{Ask, Plan, Prompt},
};
use crate::{
    actions::availability::UnavailableReason, app::Smoke, board::snapshot,
    terminal_view::TerminalView,
};
use gpui::{Context, Window};
use sheprd_client::{Method, protocol::ClientShellSnapshot};
use std::time::Duration;

pub(crate) const NEW: &str = "New worktree…";
const LOST: &str = "The host changed before the worktree was ready";

const MAKE: Script = Script {
    name: "New worktree",
    text: include_str!("worktree/new.py"),
    // A large checkout takes its time.
    limit: Duration::from_secs(120),
    failed: "The host gave no answer about the worktree",
};

/// The space a worktree is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    host: String,
    generation: u64,
    source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// A folder of the shared layout's space (Herdr 2).
    Folder(String),
    /// A Herdr 1 workspace: the snapshot's boot and id, the repository's
    /// name when it is known, and the host's folder for worktrees.
    Workspace {
        boot: String,
        id: String,
        repository: Option<String>,
        directory: String,
    },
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
    /// What runs every host script instead of SSH, for tests.
    pub(crate) run: Option<Run>,
}

impl std::fmt::Debug for WorktreeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WorktreeState {{ busy: {} }}", self.busy)
    }
}

/// The folder name for `branch`: its letters, marks and digits in any
/// script, composed (macOS returns Hangul and kana in parts), with a dash
/// for everything between them. A branch with none of these gets a short
/// name of its own, so the checkout never lands on the folder of them all
/// (herdr-app #1044).
pub(crate) fn folder_name(branch: &str) -> String {
    let composed = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(branch);
    let kept = |c: char| {
        let mark = icu_properties::props::GeneralCategoryGroup::Mark;
        let category = icu_properties::CodePointMapData::new().get(c);
        c.is_alphanumeric() || matches!(c, '.' | '_') || mark.contains(category)
    };
    let words = composed.split(|c: char| !kept(c));
    let words = words.map(|word| word.trim_matches('.'));
    let name = words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if !name.is_empty() {
        return name;
    }
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(branch.as_bytes());
    let hex = digest.iter().take(4).map(|byte| format!("{byte:02x}"));
    format!("branch-{}", hex.collect::<String>())
}

/// The folder Herdr 1's daemon makes from `branch`: lower-case ASCII letters
/// and digits, a dash for each run of anything else.
fn daemon_folder(branch: &str) -> String {
    let words = branch.split(|c: char| !c.is_ascii_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    let name = words.collect::<Vec<_>>().join("-").to_ascii_lowercase();
    if name.is_empty() {
        "worktree".to_owned()
    } else {
        name
    }
}

/// The focused Herdr 1 workspace, or the one `id` names, as an origin.
fn workspace(shown: &ClientShellSnapshot, id: Option<&str>) -> Option<Source> {
    let id = id.or(shown.focused_workspace_id.as_deref())?;
    let mut spaces = shown.workspaces.iter();
    let space = spaces.find(|space| space.workspace_id == id)?;
    Some(Source::Workspace {
        boot: shown.boot_id.clone(),
        id: id.to_owned(),
        repository: space.worktree.as_ref().map(|tree| tree.label.clone()),
        directory: shown.worktree_directory.clone(),
    })
}

/// The space `space` (the open one without it) as a worktree's origin.
pub(crate) fn origin(
    terminal: &TerminalView,
    space: Option<&str>,
) -> Result<Origin, UnavailableReason> {
    use UnavailableReason as R;
    let source = if terminal.core_mode {
        let session = crate::actions::current_core_session(terminal).ok_or(R::CoreSession)?;
        let doc = session.doc.ok_or(R::MissingTarget)?;
        let id = space.or(doc.selected.as_deref());
        let crate::core::DocRows::Readable(spaces) = doc.state else {
            return Err(R::MissingTarget);
        };
        let space = spaces.iter().find(|space| Some(space.id.as_str()) == id);
        let folder = space.map(|space| space.folder.clone());
        let folder = folder.filter(|folder| !folder.is_empty());
        folder.map(Source::Folder).ok_or(R::MissingTarget)?
    } else {
        let shown = snapshot(&terminal.live).ok_or(R::MissingSnapshot)?;
        let source = workspace(shown, space).ok_or(R::MissingTarget)?;
        if !Method::WorktreeCreate.advertised_in(&terminal.live.methods) {
            return Err(R::MissingMethod);
        }
        source
    };
    Ok(Origin {
        host: terminal.reconnect.target.clone(),
        generation: terminal.link.generation,
        source,
    })
}

impl Origin {
    /// Where the checkout for `branch` goes, when the host has said it. The
    /// host decides in the end.
    pub(crate) fn place(&self, branch: &str) -> Option<String> {
        let Source::Workspace {
            repository: Some(repository),
            directory,
            ..
        } = &self.source
        else {
            return None;
        };
        let known = !directory.is_empty() && !branch.is_empty();
        let directory = directory.trim_end_matches('/');
        let folder = daemon_folder(branch);
        known.then(|| one_line(&format!("{directory}/{repository}/{folder}")))
    }

    /// The shared layout's folder; empty on Herdr 1.
    fn folder(&self) -> &str {
        match &self.source {
            Source::Folder(folder) => folder,
            Source::Workspace { .. } => "",
        }
    }

    /// Herdr 2: a script asks and makes, and copies the files that
    /// `.worktreeinclude` names. Herdr 1 does it all itself.
    pub(crate) fn asks_first(&self) -> bool {
        matches!(self.source, Source::Folder(_))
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
    MAKE.command(&request)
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

impl Smoke {
    /// The space `shown` as a worktree's origin, when it can be one.
    pub(crate) fn worktree_origin(&self, shown: &MenuScope) -> Option<Origin> {
        if shown.host != self.terminal.reconnect.target
            || !self.terminal.live.connected
            || super::demo::is(&shown.host)
        {
            return None;
        }
        let space = shown.space.as_deref()?;
        let space = if self.terminal.core_mode {
            super::herdr2_frame::session::split_space_identity(space).1?
        } else {
            space
        };
        origin(&self.terminal, Some(space)).ok()
    }

    pub(crate) fn ask_worktree(&mut self, origin: Origin, cx: &mut Context<Self>) {
        self.shell.sidebar.long_press = None;
        self.open_prompt_soon(Prompt::new(Ask::Worktree(origin), cx), cx);
    }

    /// New Worktree from the keys, the palette or a menu: of the open space.
    pub(crate) fn ask_worktree_here(&mut self, cx: &mut Context<Self>) -> crate::Result<()> {
        let refused = |reason: UnavailableReason| crate::Error::Ssh(reason.to_string());
        if self.input_modal() || self.new_space_open() {
            return Err(refused(UnavailableReason::Context));
        }
        let origin = origin(&self.terminal, None).map_err(refused)?;
        self.actions.palette.retire();
        self.ask_worktree(origin, cx);
        Ok(())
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
            // Herdr 1 needs no question: the sheet shows the folder.
            _ if !origin.asks_first() => {
                let made = button.then(|| self.make_herdr1_worktree(&origin, &branch));
                if matches!(made, Some(Ok(()))) {
                    self.close_prompt(window, cx);
                }
                made.unwrap_or(Ok(()))
            }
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

    /// The host makes the worktree and opens it, by its own request.
    fn make_herdr1_worktree(&mut self, origin: &Origin, branch: &str) -> Result<(), String> {
        let Source::Workspace { boot, id, .. } = &origin.source else {
            return Err(LOST.into());
        };
        if branch.is_empty() {
            return Err("Write a branch".into());
        }
        if !self.worktree_here(origin) {
            return Err(LOST.into());
        }
        let params = serde_json::json!({
            "workspace_id": id, "base": "HEAD", "branch": branch,
            "focus": true, "trust_repository": false,
        });
        let asked = self.herdr1_request(boot, Method::WorktreeCreate, params);
        asked.map_err(|error| error.to_string())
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
        let run = state.run.clone().unwrap_or_else(|| MAKE.run());
        if let Some(prompt) = &mut self.shell.prompt {
            prompt.plan = Plan::Asked(asked);
        }
        let command = command(origin.folder(), &branch, None);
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
        let run = self
            .shell
            .worktree
            .run
            .clone()
            .unwrap_or_else(|| MAKE.run());
        let command = command(origin.folder(), &planned.branch, Some(&planned));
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

/// What a host is sent, for `remote_sh_tests.rs`.
#[cfg(test)]
pub(crate) fn script() -> String {
    MAKE.command(&[""])
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
mod tests;
