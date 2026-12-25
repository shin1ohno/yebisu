//! The folder a new Herdr 2 space starts in (herdr-app #1260, #1901). The
//! host's folders are listed over SSH by a fixed script (`folders.py`), so a
//! host that runs only herdr-core has them too. The folder shown is the one
//! that is used; without this step the core chooses, as before.
use super::choice_button;
use crate::{
    app::Smoke,
    core::DocRows,
    shell::{
        HerdrKind, demo,
        herdr2_frame::session::one_line,
        host_script::Script,
        hosts_sheet::options_field::{FieldKind, OptionsField},
        style,
    },
};
use gpui::{AnyElement, Context, Entity, KeyDownEvent, div, prelude::*, px, rgb};
use std::time::Duration;

const LIST: Script = Script {
    name: "Browse",
    text: include_str!("folders.py"),
    limit: Duration::from_secs(10),
    failed: "The host did not list its folders",
};
/// The most folders of other spaces offered.
const RECENT: usize = 5;
/// The height of the list of folders; it scrolls past that.
const LIST_HEIGHT: f32 = 220.;
const EMPTY: &str = "No folders here";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Listing {
    path: String,
    home: String,
    folders: Vec<String>,
}

/// The folder step of the open New space sheet.
#[derive(Debug, Default)]
pub(super) struct Folders {
    /// Open: the folder shown is the space's.
    at: Option<Listing>,
    opened: bool,
    loading: bool,
    error: Option<String>,
    path: Option<Entity<OptionsField>>,
    /// Bumped by each question, so a late answer is dropped.
    asked: u64,
}

impl Folders {
    /// Another host was chosen: nothing known here is about it.
    pub(super) fn reset(&mut self) {
        *self = Self {
            asked: self.asked + 1,
            ..Self::default()
        };
    }

    /// The question is not answered: what would be created is not known yet.
    pub(super) fn waiting(&self) -> bool {
        self.loading
    }

    /// The folder the space starts in; `None` leaves it to the core.
    pub(super) fn chosen(&self) -> Option<&str> {
        let at = self.at.as_ref().filter(|_| self.opened);
        at.map(|at| at.path.as_str())
    }
}

/// `folders.py`'s answer.
fn listing(answer: Result<Vec<String>, String>) -> Result<Listing, String> {
    let mut fields = answer?.into_iter();
    let (path, home) = fields.next().zip(fields.next()).unwrap_or_default();
    if !path.starts_with('/') {
        return Err(LIST.failed.to_owned());
    }
    Ok(Listing {
        path,
        home,
        folders: fields.filter(|name| !name.is_empty()).collect(),
    })
}

/// `path` with the home folder as `~`.
fn short(path: &str, home: &str) -> String {
    let rest = path.strip_prefix(home).filter(|_| home.len() > 1);
    let rest = rest.filter(|rest| rest.is_empty() || rest.starts_with('/'));
    let path = rest.map_or_else(|| path.to_owned(), |rest| format!("~{rest}"));
    // Whole: the path field asks for it again as it reads.
    path.replace(char::is_control, " ")
}

fn join(path: &str, name: &str) -> String {
    format!("{}/{name}", path.trim_end_matches('/'))
}

fn parent(path: &str) -> Option<String> {
    let (parent, name) = path.trim_end_matches('/').rsplit_once('/')?;
    (!name.is_empty()).then(|| if parent.is_empty() { "/" } else { parent }.to_owned())
}

impl Smoke {
    /// Folder…: the home folder first; pressed again, the core chooses.
    fn toggle_folders(&mut self, cx: &mut Context<Self>) {
        let Some(chooser) = self.shell.herdr2.new_space.as_mut() else {
            return;
        };
        let folders = &mut chooser.folders;
        if folders.opened {
            folders.reset();
            return;
        }
        folders.opened = true;
        let kind = FieldKind::Prompt("new-space-path", "~/src/app");
        folders.path = Some(cx.new(|cx| OptionsField::of(kind, String::new(), cx)));
        self.list_folder(String::new(), cx);
    }

    /// Shows the folder `path` of the chosen host, and starts there.
    pub(super) fn list_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(chooser) = self.shell.herdr2.new_space.as_mut() else {
            return;
        };
        let Some(host) = chooser.host().map(str::to_owned) else {
            return;
        };
        let folders = &mut chooser.folders;
        folders.asked += 1;
        folders.loading = true;
        folders.error = None;
        let asked = folders.asked;
        self.on_host(&host, LIST, &[&path], cx, move |this, answer, cx| {
            let chooser = this.shell.herdr2.new_space.as_mut();
            let folders = chooser.map(|chooser| &mut chooser.folders);
            let Some(folders) = folders.filter(|folders| folders.asked == asked) else {
                return;
            };
            folders.loading = false;
            match listing(answer) {
                Ok(at) => {
                    if let Some(field) = &folders.path {
                        let text = short(&at.path, &at.home);
                        field.update(cx, |field, _| field.set_text(text));
                    }
                    folders.at = Some(at);
                }
                // What was shown before stays the space's folder.
                Err(why) => folders.error = Some(why),
            }
        });
    }

    /// The path field's Return.
    fn list_typed(&mut self, cx: &mut Context<Self>) {
        let chooser = self.shell.herdr2.new_space.as_ref();
        let field = chooser.and_then(|chooser| chooser.folders.path.clone());
        if let Some(field) = field.filter(|field| !field.read(cx).composing()) {
            let path = field.read(cx).text().trim().to_owned();
            self.list_folder(path, cx);
        }
    }

    /// A path typed but not read yet: Create reads it first, so the folder
    /// that is used is one the sheet has shown. True when it did.
    pub(super) fn list_unread(&mut self, cx: &mut Context<Self>) -> bool {
        let chooser = self.shell.herdr2.new_space.as_ref();
        let unread = chooser.map(|chooser| &chooser.folders).filter(|folders| {
            let field = folders.path.as_ref().filter(|_| folders.opened);
            field.is_some_and(|field| {
                let typed = field.read(cx).text().trim().to_owned();
                let at = folders.at.as_ref();
                !typed.is_empty() && at.is_none_or(|at| typed != short(&at.path, &at.home))
            })
        });
        let unread = unread.is_some();
        if unread {
            self.list_typed(cx);
        }
        unread
    }

    /// The folders of the spaces `host` has, the first ones.
    fn space_folders(&self, host: &str) -> Vec<String> {
        let view = self.terminal_for(host, HerdrKind::Herdr2);
        let sessions = view.and_then(|view| {
            let core = view.core.as_ref()?;
            Some(core.sessions(view.live.input_epoch))
        });
        let mut folders = Vec::new();
        for doc in sessions.into_iter().flatten().filter_map(|row| row.doc) {
            if let DocRows::Readable(spaces) = doc.state {
                for folder in spaces.into_iter().map(|space| space.folder) {
                    if !folder.is_empty() && !folders.contains(&folder) {
                        folders.push(folder);
                    }
                }
            }
        }
        folders.truncate(RECENT);
        folders
    }

    /// The folder step under the Herdr choice; `None` on Herdr 1, whose own
    /// new space takes no folder.
    pub(super) fn render_folders(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chooser = self.shell.herdr2.new_space.as_ref()?;
        let (host, _) = chooser
            .choice_now()
            // The demo has no folders to list.
            .filter(|(host, kind)| *kind == HerdrKind::Herdr2 && !demo::is(host))?;
        let folders = &chooser.folders;
        let label = match folders.chosen().zip(folders.at.as_ref()) {
            Some((path, at)) => format!("Folder: {}", short(path, &at.home)),
            None => "Choose a folder…".to_owned(),
        };
        let toggle = choice_button(("new-space-folder", 0), label, folders.opened).on_click(
            cx.listener(|this, _, _, cx| {
                this.toggle_folders(cx);
                cx.notify();
            }),
        );
        let step = div().flex().flex_col().min_h_0().child(toggle);
        if !folders.opened {
            return Some(step.into_any_element());
        }
        let muted = |text: String| {
            div()
                .px(px(style::metric::SIDE))
                .text_color(rgb(style::color::MUTED))
                .child(text)
        };
        let row = |id, label: String, path: String, cx: &mut Context<Self>| {
            choice_button(id, one_line(&label), false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.list_folder(path.clone(), cx);
                    cx.notify();
                },
            ))
        };
        let mut list = div()
            .id("new-space-folders")
            .flex()
            .flex_col()
            .max_h(px(LIST_HEIGHT))
            .overflow_y_scroll();
        if let Some(at) = &folders.at {
            if let Some(up) = parent(&at.path) {
                list = list.child(row(("new-space-up", 0), "↑ Up".into(), up, cx));
            }
            for (index, name) in at.folders.iter().enumerate() {
                let path = join(&at.path, name);
                list = list.child(row(("new-space-in", index), name.clone(), path, cx));
            }
            if at.folders.is_empty() && !folders.loading && folders.error.is_none() {
                list = list.child(muted(EMPTY.into()).debug_selector(|| "new-space-empty".into()));
            }
            // Where the other spaces are, while nothing is chosen yet.
            let recent = self.space_folders(host);
            if at.path == at.home && !recent.is_empty() {
                list = list.child(muted("Folders of your spaces".into()));
                for (index, path) in recent.into_iter().enumerate() {
                    let label = short(&path, &at.home);
                    list = list.child(row(("new-space-recent", index), label, path, cx));
                }
            }
        }
        let field = folders.path.clone().map(|field| {
            div()
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "enter" {
                        this.list_typed(cx);
                    }
                }))
                .child(field)
        });
        Some(
            step.children(field)
                .children(folders.error.clone().map(|why| {
                    div()
                        .debug_selector(|| "new-space-folder-error".into())
                        .px(px(style::metric::SIDE))
                        .text_color(rgb(style::color::RED))
                        .child(why)
                }))
                .when(folders.loading, |step| {
                    step.child(muted("Reading folders…".into()))
                })
                .child(list)
                .into_any_element(),
        )
    }
}

/// What a host is sent, for `remote_sh_tests.rs`.
#[cfg(test)]
pub(crate) fn script() -> String {
    LIST.command(&["/"])
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
