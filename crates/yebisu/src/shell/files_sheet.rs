//! The files sheet: files of the connected host, read only
//! (docs/host-files.md). A path in a terminal opens it (terminal_links/file.rs). Its pages
//! are a stack: Back goes to the one before, with what it showed.
//!
//! While it is open the terminal receives nothing: the sheet holds the
//! window focus and the terminal's input is detached and fenced
//! (`KeyOwner::FilesSheet`, `footer/keys.rs`).
mod document;
mod folder;
mod lines;
mod view;

use crate::{
    app::Smoke,
    host_files::{
        self, Error, HostPath,
        listing::Listing,
        preview::Preview,
        reader::{Answer, Ask, Owner, Reader, Run},
        selection::{Place, Selection},
    },
    terminal_links,
};
use gpui::{
    ClipboardItem, Context, FocusHandle, ListAlignment, ListOffset, ListState, RenderImage,
    ScrollStrategy, UniformListScrollHandle, Window, px,
};
use std::sync::Arc;

/// Pages kept behind the one shown.
const MAX_PAGES: usize = 32;
/// Rows one page key moves, and points one step moves a formatted document.
const PAGE: isize = 20;
const STEP: f32 = 20.;
/// How far past the sheet's edge a formatted document is laid out.
const OVERDRAW: f32 = 400.;

/// What a page draws.
#[derive(Debug)]
enum Content {
    Loading,
    File(Preview),
    Folder(Listing),
}

#[derive(Debug)]
struct Page {
    ask: Ask,
    content: Content,
    /// Why the last read failed; what was read before stays below it.
    error: Option<Error>,
    /// The line to show first, from 0: the path was printed with it.
    line: Option<usize>,
    /// Markdown shown as its source.
    source: bool,
    blocks: ListState,
    lines: UniformListScrollHandle,
    /// The row the keys moved to the top.
    top: usize,
    selection: Option<Selection>,
    /// Where a press on a line began, until it ends.
    pressed: Option<Place>,
    /// That press selected characters, so its end is no tap.
    dragged: bool,
}

impl Page {
    fn new(ask: Ask) -> Self {
        Self {
            ask,
            content: Content::Loading,
            error: None,
            line: None,
            source: false,
            blocks: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            lines: UniformListScrollHandle::new(),
            top: 0,
            selection: None,
            pressed: None,
            dragged: false,
        }
    }

    fn path(&self) -> &HostPath {
        match &self.ask {
            Ask::File(path) | Ask::Folder(path) => path,
        }
    }

    /// Moves the page shown as `key` says; false for another key.
    fn scroll(&mut self, key: &str) -> bool {
        let formatted =
            matches!(&self.content, Content::File(Preview::Markdown { .. })) && !self.source;
        let rows = match &self.content {
            Content::Folder(listing) => listing.entries.len() + 1,
            Content::File(Preview::Text(source) | Preview::Markdown { source, .. }) => {
                source.lines.len()
            }
            _ => 0,
        };
        let (steps, end) = match key {
            "up" => (-1, false),
            "down" => (1, false),
            "pageup" => (-PAGE, false),
            "pagedown" | "space" => (PAGE, false),
            "home" => (0, false),
            "end" => (0, true),
            _ => return false,
        };
        if formatted {
            match (steps, end) {
                (0, true) => self.blocks.scroll_to_end(),
                (0, false) => self.blocks.scroll_to(ListOffset::default()),
                _ => self.blocks.scroll_by(px(steps as f32 * STEP)),
            }
            return true;
        }
        let last = rows.saturating_sub(1);
        self.top = match (steps, end) {
            (0, true) => last,
            (0, false) => 0,
            _ => self.top.saturating_add_signed(steps).min(last),
        };
        self.lines
            .scroll_to_item_strict(self.top, ScrollStrategy::Top);
        true
    }

    /// The text of the selected lines, as the file has it.
    fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        Some(match &self.content {
            Content::File(Preview::Text(source) | Preview::Markdown { source, .. }) => selection
                .copy(source.lines.len(), |index| {
                    Some((source.raw.get(index)?, source.lines.get(index)?))
                }),
            _ => return None,
        })
    }

    /// The texture this page drew, which goes with it.
    fn texture(&self) -> Option<Arc<RenderImage>> {
        match &self.content {
            Content::File(Preview::Picture(picture)) => Some(picture.image.clone()),
            _ => None,
        }
    }

    /// Shows `answer`; false when that changes nothing on screen.
    fn receive(&mut self, answer: Result<Answer, Error>) -> bool {
        match answer {
            Ok(Answer::Folder(listing)) => {
                let failed = self.error.take().is_some();
                let same = matches!(&self.content, Content::Folder(shown) if *shown == listing);
                self.content = Content::Folder(listing);
                return failed || !same;
            }
            Ok(Answer::File(preview)) => {
                if let Preview::Markdown { document, .. } = &preview {
                    self.blocks.reset(document.blocks.len());
                }
                if let (Some(line), Content::Loading) = (self.line, &self.content) {
                    self.top = line;
                    self.lines
                        .scroll_to_item_strict(line, ScrollStrategy::Center);
                }
                self.content = Content::File(preview);
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error);
                return true;
            }
        }
        // The lines are others now.
        self.selection = None;
        self.pressed = None;
        true
    }
}

#[derive(Debug)]
struct Sheet {
    reader: Reader,
    focus: FocusHandle,
    pages: Vec<Page>,
    /// A web address of a document, tapped and not yet confirmed.
    link: Option<String>,
}

#[derive(Default)]
pub(crate) struct FilesSheetState {
    sheet: Option<Sheet>,
    /// Textures no page shows any more; the next frame frees them.
    retired: Vec<Arc<RenderImage>>,
    /// What runs the scripts instead of SSH; tests set their own.
    pub(crate) run: Option<Run>,
}

impl std::fmt::Debug for FilesSheetState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesSheetState")
            .field("sheet", &self.sheet)
            .finish_non_exhaustive()
    }
}

impl Smoke {
    pub(crate) fn files_sheet_open(&self) -> bool {
        self.shell.files_sheet.sheet.is_some()
    }

    /// The connection shown now, which a read belongs to.
    fn files_owner(&self) -> Owner {
        Owner {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
        }
    }

    fn files_reader(&self) -> Option<Reader> {
        let run = self.shell.files_sheet.run.clone();
        Reader::start(self.files_owner(), run.or_else(host_files::runner)?)
    }

    /// Opens the sheet with `ask` and gives it the keys. False when another
    /// sheet is open or no host is connected.
    pub(crate) fn open_files_sheet(
        &mut self,
        ask: Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.open_files_at(ask, None, window, cx)
    }

    /// The same, at `line` (from 1) of a file: Markdown shows its source
    /// then, as only that has lines.
    pub(crate) fn open_files_at(
        &mut self,
        ask: Ask,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input_modal() || !self.terminal.open || !self.terminal.live.connected {
            return false;
        }
        let Some(mut reader) = self.files_reader() else {
            return false;
        };
        let mut page = Page::new(ask.clone());
        page.line = line.and_then(|line| line.checked_sub(1));
        page.source = page.line.is_some();
        reader.ask(ask);
        self.retire_palette_in_window(cx);
        self.shell.sidebar.long_press = None;
        let focus = cx.focus_handle();
        self.shell.files_sheet.sheet = Some(Sheet {
            reader,
            focus: focus.clone(),
            pages: vec![page],
            link: None,
        });
        self.hand_keys_to_files_sheet(&focus, window, cx);
        cx.notify();
        true
    }

    /// Gives the open sheet its keys back after another one over it closed.
    /// False when no sheet is open.
    pub(crate) fn refocus_files_sheet(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let sheet = self.shell.files_sheet.sheet.as_ref();
        if let Some(sheet) = sheet {
            sheet.focus.focus(window, cx);
        }
        sheet.is_some()
    }

    /// The lines read, or why there are none; `None` while they are read.
    #[cfg(test)]
    pub(crate) fn files_sheet_lines(&self) -> Option<Result<Vec<String>, Error>> {
        let page = self.shell.files_sheet.sheet.as_ref()?.pages.last()?;
        match (&page.error, &page.content) {
            (Some(error), _) => Some(Err(error.clone())),
            (None, Content::File(Preview::Text(source) | Preview::Markdown { source, .. })) => {
                Some(Ok(source.lines.clone()))
            }
            _ => None,
        }
    }

    /// Closes the sheet; what it reads stops and the terminal gets its keys
    /// back.
    pub(crate) fn close_files_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.shell.files_sheet;
        if let Some(sheet) = state.sheet.take() {
            let textures = sheet.pages.iter().filter_map(Page::texture);
            state.retired.extend(textures);
            self.return_keys_to_terminal(window, cx);
            cx.notify();
        }
    }

    /// One step back: an address to confirm, then a page, then the sheet.
    fn files_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.shell.files_sheet;
        let Some(sheet) = &mut state.sheet else {
            return;
        };
        if sheet.link.take().is_some() {
            cx.notify();
        } else if sheet.pages.len() > 1 {
            sheet.reader.cancel();
            let left = sheet.pages.pop();
            state.retired.extend(left.and_then(|page| page.texture()));
            let unread = sheet.pages.last().is_some_and(|page| {
                page.error.is_none() && matches!(page.content, Content::Loading)
            });
            if unread {
                self.files_refresh(cx);
            }
            cx.notify();
        } else {
            self.close_files_sheet(window, cx);
        }
    }

    /// Refresh. A read that is on its way already answers it.
    fn files_refresh(&mut self, cx: &mut Context<Self>) {
        let sheet = self.shell.files_sheet.sheet.as_ref();
        if sheet.is_some_and(|sheet| !sheet.reader.waiting()) {
            self.files_ask(cx);
        }
    }

    /// Opens a page over the one shown.
    fn files_push(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let state = &mut self.shell.files_sheet;
        let Some(sheet) = &mut state.sheet else {
            return;
        };
        sheet.link = None;
        if sheet.pages.len() == MAX_PAGES {
            let oldest = sheet.pages.remove(0);
            state.retired.extend(oldest.texture());
        }
        sheet.pages.push(Page::new(ask));
        self.files_ask(cx);
        cx.notify();
    }

    /// Asks for the page shown, on the connection shown now.
    fn files_ask(&mut self, cx: &mut Context<Self>) {
        let owner = self.files_owner();
        let connected = self.terminal.live.connected;
        let Some(sheet) = &self.shell.files_sheet.sheet else {
            return;
        };
        // Another host may be shown by now: its files are not these.
        let renewed = if *sheet.reader.owner() == owner {
            None
        } else if sheet.reader.owner().host == owner.host && connected {
            self.files_reader()
        } else {
            if let Some(sheet) = &mut self.shell.files_sheet.sheet
                && let Some(page) = sheet.pages.last_mut()
            {
                page.error = Some(Error::Changed);
            }
            cx.notify();
            return;
        };
        let Some(sheet) = &mut self.shell.files_sheet.sheet else {
            return;
        };
        if let Some(reader) = renewed {
            sheet.reader = reader;
        }
        if let Some(page) = sheet.pages.last_mut() {
            sheet.reader.ask(page.ask.clone());
            if page.error.take().is_some() {
                cx.notify();
            }
        }
    }

    /// The app timer's share: the newest answer reaches the page it is for.
    pub(crate) fn poll_files_sheet(&mut self, cx: &mut Context<Self>) {
        let owner = self.files_owner();
        let state = &mut self.shell.files_sheet;
        if let Some(sheet) = &mut state.sheet
            && let Some(answer) = sheet.reader.take(&owner)
            && let Some(page) = sheet.pages.last_mut()
        {
            let shown = page.texture().filter(|_| answer.is_ok());
            state.retired.extend(shown);
            if page.receive(answer) {
                cx.notify();
            }
        }
        crate::qa_ax::report("files_sheet", || self.files_sheet_qa());
    }

    /// `qa.state`'s `files_sheet`: null while closed.
    fn files_sheet_qa(&self) -> serde_json::Value {
        let page = self.shell.files_sheet.sheet.as_ref().and_then(|sheet| {
            let page = sheet.pages.last()?;
            Some((sheet.pages.len(), page))
        });
        let Some((pages, page)) = page else {
            return serde_json::Value::Null;
        };
        serde_json::json!({
            "path": page.path().as_str(),
            "pages": pages,
            "loading": matches!(page.content, Content::Loading),
            "source": page.source,
            "selected": page.selection.map(|selection| selection.count()),
            "error": page.error.as_ref().map(ToString::to_string),
        })
    }

    /// The folder of the focused terminal, or the login folder when Herdr
    /// reports none; else why its files cannot be shown.
    pub(crate) fn focused_folder(&self) -> Result<HostPath, String> {
        if !self.terminal.live.connected {
            return Err("Not connected".into());
        }
        if crate::shell::demo::is(&self.terminal.reconnect.target) {
            return Err("The demo has no files".into());
        }
        if !self.setup.hosts.contains(&self.terminal.reconnect.target) {
            return Err("This host is not saved".into());
        }
        let folder = self.pane_files(None)?;
        let folder = folder.unwrap_or_else(|| "~".into());
        HostPath::resolve(&folder, None).map_err(|_| "The folder is not known".into())
    }

    /// The folder of `pane`, or of the focused one, as Herdr reports it. A
    /// pane that only shows another terminal (`hc attach`) counts as that one.
    /// Refused for a terminal that runs on another machine: its files are not
    /// on the connected host.
    pub(crate) fn pane_files(&self, pane: Option<&str>) -> Result<Option<String>, &'static str> {
        let snapshot = self.terminal.live.snapshot.as_ref();
        let Some(pane) = pane.or_else(|| snapshot?.focused_pane_id.as_deref()) else {
            return Ok(None);
        };
        if let Some(core) = &self.terminal.core {
            let shown = core.views().remove(pane);
            let address = shown.as_deref().unwrap_or(pane);
            if crate::core::other_machine(address).is_some() {
                return Err("Its files are on another machine of this host");
            }
            return Ok(core.terminals().folder(address));
        }
        let pane = snapshot.and_then(|s| s.panes.iter().find(|p| p.pane_id == pane));
        Ok(pane.and_then(|p| p.foreground_cwd.clone().or_else(|| p.cwd.clone())))
    }

    /// Copies the selected lines to the clipboard and ends the selection.
    fn files_copy(&mut self, cx: &mut Context<Self>) {
        let sheet = self.shell.files_sheet.sheet.as_mut();
        let Some(page) = sheet.and_then(|sheet| sheet.pages.last_mut()) else {
            return;
        };
        if let Some(text) = page.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            page.selection = None;
            cx.notify();
        }
    }

    /// A link of the document was tapped: its address is shown first.
    fn files_link(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.shell.files_sheet.sheet {
            sheet.link = terminal_links::web_address(url);
            cx.notify();
        }
    }

    /// Open in Browser, for the address the sheet shows.
    fn files_open_link(&mut self, cx: &mut Context<Self>) {
        let sheet = self.shell.files_sheet.sheet.as_mut();
        if let Some(url) = sheet.and_then(|sheet| sheet.link.take()) {
            // Only the pane's own host is read, so `localhost` there is that host.
            self.open_web_link(&url, None, None, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "files_sheet_tests.rs"]
mod tests;
