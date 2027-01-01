//! What the Changes view draws: the files by repository, and the chosen
//! file's difference beside them, or over them in a narrow window.
use super::{
    ChangesState,
    colors::{Colors, Row as RowColors, ink},
    diff::{Diff, Kind, Line},
    kept::{FileId, Kept},
    listing::{File, Listing, Repo, Status},
    select::Rows,
    select_view, text as host_text,
};
use crate::shell::text_size::{TextPoints as _, drawn, line as line_height};
use crate::{
    app::Smoke,
    qa_ax::ids,
    shell::style::{color, metric, radius, shadow, text, tint, weight},
};
use gpui::{
    AnyElement, Context, Div, HighlightStyle, KeyDownEvent, ListHorizontalSizingBehavior,
    Modifiers, MouseButton, Rgba, StyledText, Window, div, prelude::*, px, rgb, uniform_list,
};
use std::{
    ops::{Range, RangeInclusive},
    sync::Arc,
};

pub(super) const CLOSE: &str = "Close";
pub(super) const FILES: &str = "Files";
pub(super) const REFRESH: &str = "Refresh";
pub(super) const STOP: &str = "Stop";
pub(super) const TITLE: &str = "Changes";
const READING: &str = "Reading…";
const STOPPED: &str = "Not read. Tap Refresh to read it.";
const NOTHING_CHOSEN: &str = "Choose a file to see what changed in it.";
pub(super) const NO_REPOSITORY: &str =
    "No git repository in this folder or in the three levels of folders below it.";
/// Header buttons keep one width, so Refresh and Stop change nothing around them.
const BUTTON_WIDTH: f32 = 88.;
const LIST_WIDTH: f32 = 300.;
const MAX_WIDTH: f32 = 1_200.;
/// A narrower view shows the files or the difference, not both.
const BOTH_WIDTH: f32 = 700.;
pub(super) const LINE_HEIGHT: f32 = 20.;
const NUMBER_WIDTH: f32 = 48.;
const MARK_WIDTH: f32 = 20.;
const CODE_FONT: &str = "SauceCodePro Nerd Font Mono";

/// The rows chosen to be copied, and their colours.
type Chosen = Option<(RangeInclusive<usize>, Colors)>;

/// One row of the file list; every row has the same height.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Repo(usize),
    File(usize, usize),
    Note(String),
}

/// The rows of `listing`: repositories with changes, then what is left out.
pub(super) fn rows(listing: &Listing) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut clean = 0;
    for (at, repo) in listing.repos.iter().enumerate() {
        if repo.files.is_empty() && !repo.unreadable && !repo.cut {
            clean += 1;
            continue;
        }
        rows.push(Row::Repo(at));
        rows.extend((0..repo.files.len()).map(|file| Row::File(at, file)));
        if repo.unreadable {
            rows.push(Row::Note("git could not read this repository.".into()));
        } else if repo.cut {
            rows.push(Row::Note("More files are not shown.".into()));
        }
    }
    if listing.repos.is_empty() {
        rows.push(Row::Note(NO_REPOSITORY.into()));
    }
    match clean {
        0 => {}
        1 => rows.push(Row::Note("1 repository without changes".into())),
        _ => rows.push(Row::Note(format!("{clean} repositories without changes"))),
    }
    if listing.more {
        rows.push(Row::Note("More repositories are not shown.".into()));
    }
    rows
}

impl Smoke {
    /// The open view over everything, or `None` while it is closed.
    pub(crate) fn render_changes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.shell.changes;
        let kept = state.shown()?;
        let focus = state.focus.clone()?;
        let available = window.fully_visible_bounds();
        let margin = metric::SIDE;
        let width = (f32::from(available.size.width) - 2. * margin).clamp(0., MAX_WIDTH);
        let height = (f32::from(available.size.height) - 2. * margin).max(0.);
        let both = width >= BOTH_WIDTH;
        let file_shown = kept.selected.is_some();
        let theme = self.terminal_theme();
        let colors = Colors::new(&theme);
        let chosen = kept.diff.as_ref().and_then(|diff| state.lines.rows(diff));
        let chosen = chosen.map(|rows| (rows, colors.selected(&theme)));
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .when(both || !file_shown, |body| {
                body.child(
                    file_pane(state, kept, cx)
                        .when(both, |pane| {
                            pane.w(px(LIST_WIDTH))
                                .border_r_1()
                                .border_color(rgb(color::RAISED))
                        })
                        .when(!both, Div::flex_1),
                )
            })
            .when(both || file_shown, |body| {
                body.child(diff_pane(state, kept, colors, chosen, cx))
            });
        let panel = div()
            .id("changes")
            .debug_selector(|| "changes".into())
            .track_focus(&focus)
            .absolute()
            .left(available.origin.x + px((f32::from(available.size.width) - width) / 2.))
            .top(available.origin.y + px(margin))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .bg(rgb(color::SURFACE))
            .text_color(rgb(color::TEXT))
            .border_1()
            .border_color(rgb(color::RAISED))
            .rounded(radius::of(radius::SHEET))
            .shadow(vec![shadow::SHEET.box_shadow()])
            .overflow_hidden()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key == "c" && key.modifiers == Modifiers::command() {
                    this.copy_changes(cx);
                } else if key.key == "escape" && this.changes_copied().is_some() {
                    // The selection first, then the view.
                    this.changes_deselect(cx);
                } else if key.key == "escape" {
                    this.close_changes(window, cx);
                }
                cx.stop_propagation();
                window.prevent_default();
            }))
            .child(header(state, kept, !both && file_shown, cx))
            .child(body);
        Some(
            div()
                .id("changes-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg::<Rgba>(tint::SHEET_SCRIM.into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }
}

fn header_button(id: &'static str, label: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .w(px(BUTTON_WIDTH))
        .h(px(metric::TOUCH))
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(color::ACCENT))
        .child(label)
}

fn header(state: &ChangesState, kept: &Kept, back: bool, cx: &mut Context<Smoke>) -> Div {
    let first = if back {
        header_button("changes-files", FILES)
            .on_click(cx.listener(|this, _, _, cx| this.deselect_change(cx)))
    } else {
        header_button("changes-close", CLOSE)
            .on_click(cx.listener(|this, _, window, cx| this.close_changes(window, cx)))
            .children(crate::qa_ax::mark(ids::CHANGES_CLOSE, CLOSE))
    };
    let again = if state.busy() { STOP } else { REFRESH };
    div()
        .h(px(metric::SHEET_HEADER))
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(px(metric::SMALL_INSET))
        .border_b_1()
        .border_color(rgb(color::RAISED))
        .child(first)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_points(text::SHEET_TITLE)
                        .font_weight(weight::SEMIBOLD)
                        .child(TITLE),
                )
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(host_text::line(&kept.key.folder)),
                ),
        )
        .child(
            header_button("changes-refresh", again)
                .on_click(cx.listener(|this, _, _, cx| this.refresh_changes(cx))),
        )
}

/// A line of the app's own words where a list or a file would be.
fn words(id: &'static str, words: String, ink: u32) -> Div {
    div()
        .debug_selector(move || id.into())
        .p(px(metric::SIDE))
        .text_color(rgb(ink))
        .child(words)
}

fn file_pane(state: &ChangesState, kept: &Kept, cx: &mut Context<Smoke>) -> Div {
    let red = ink(color::RED, color::SURFACE);
    let list = kept.listing.clone().map(|listing| {
        let rows = rows(&listing);
        let selected = kept.selected.clone();
        uniform_list(
            "changes-list",
            rows.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                rows.get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(row, at)| list_row(row, at, &listing, selected.as_ref(), cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&kept.list_scroll)
        .flex_1()
        .min_h_0()
    });
    let waiting = (list.is_none() && state.list_error.is_none()).then(|| {
        let text = if state.list_id.is_some() {
            READING
        } else {
            STOPPED
        };
        words("changes-reading", text.into(), color::MUTED)
    });
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .h_full()
        .children(
            state
                .list_error
                .as_ref()
                .map(|error| words("changes-error", error.to_string(), red)),
        )
        .children(waiting)
        .children(list)
}

fn list_row(
    row: &Row,
    at: usize,
    listing: &Listing,
    selected: Option<&FileId>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let line = div()
        .h(px(metric::TOUCH))
        .w_full()
        .px(px(metric::INSET))
        .flex()
        .items_center()
        .gap(px(metric::INLINE_GAP));
    match row {
        Row::Repo(repo) => match listing.repos.get(*repo) {
            Some(repo) => repo_row(line, repo).into_any_element(),
            None => line.into_any_element(),
        },
        Row::Note(note) => line
            .text_points(text::SECONDARY)
            .text_color(rgb(color::MUTED))
            .child(note.clone())
            .into_any_element(),
        Row::File(repo, file) => {
            let Some((repo, file)) = listing
                .repos
                .get(*repo)
                .and_then(|repo| Some((repo, repo.files.get(*file)?)))
            else {
                return line.into_any_element();
            };
            let id = FileId {
                top: repo.top.clone(),
                path: file.path.clone(),
            };
            let chosen = selected == Some(&id);
            file_row(line, file)
                .id(("changes-file", at))
                .debug_selector(move || format!("changes-file-{at}"))
                .aria_label(format!(
                    "{} {}",
                    file.status.label(),
                    host_text::name(&file.path)
                ))
                .aria_selected(chosen)
                .when(chosen, |row| row.bg::<Rgba>(tint::SELECTED.into()))
                .on_click(cx.listener(move |this, _, _, cx| this.select_change(id.clone(), cx)))
                .into_any_element()
        }
    }
}

fn repo_row(line: Div, repo: &Repo) -> Div {
    line.child(
        div()
            .min_w_0()
            .truncate()
            .font_weight(weight::SEMIBOLD)
            .child(repo.name.clone()),
    )
    .children(repo.branch.clone().map(|branch| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_points(text::SECONDARY)
            .text_color(rgb(color::MUTED))
            .child(branch)
    }))
}

fn file_row(line: Div, file: &File) -> Div {
    let hue = match file.status {
        Status::Added | Status::Copied | Status::Untracked => color::GREEN,
        Status::Modified | Status::Renamed | Status::TypeChanged => color::YELLOW,
        Status::Conflicted | Status::Deleted => color::RED,
    };
    // A folder's own path ends in its slash.
    let end = file.path.len().saturating_sub(1);
    let cut = file.path[..end]
        .iter()
        .rposition(|byte| *byte == b'/')
        .map_or(0, |at| at + 1);
    let (folder, name) = file.path.split_at(cut);
    line.child(
        div()
            .w(px(metric::SIDE))
            .flex_shrink_0()
            .font_weight(weight::BOLD)
            .text_color(rgb(ink(hue, color::SURFACE)))
            .child(file.status.letter()),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().child(host_text::name(name)))
            .when(!folder.is_empty(), |names| {
                names.child(
                    div()
                        .truncate()
                        .text_points(text::SMALL)
                        .text_color(rgb(color::MUTED))
                        .child(host_text::name(folder)),
                )
            }),
    )
}

fn diff_pane(
    state: &ChangesState,
    kept: &Kept,
    colors: Colors,
    chosen_rows: Chosen,
    cx: &mut Context<Smoke>,
) -> Div {
    let plain = colors.plain;
    let ground = plain.ground;
    let chosen = kept.selected.as_ref().map(|file| {
        div()
            .flex_shrink_0()
            .px(px(metric::INSET))
            .py(px(metric::SMALL_INSET))
            .truncate()
            .bg(rgb(color::SURFACE))
            .border_b_1()
            .border_color(rgb(color::RAISED))
            .child(host_text::name(&file.path))
    });
    let error = state.file_error.as_ref().map(|error| {
        words(
            "changes-file-error",
            error.to_string(),
            ink(color::RED, ground),
        )
    });
    let waiting = if kept.selected.is_none() {
        Some(NOTHING_CHOSEN)
    } else if kept.diff.is_none() && error.is_none() {
        Some(if state.busy() { READING } else { STOPPED })
    } else {
        None
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(rgb(ground))
        .children(chosen)
        .children(error)
        .children(waiting.map(|text| words("changes-waiting", text.into(), plain.quiet)))
        .children(
            kept.diff
                .clone()
                .map(|diff| diff_list(diff, state, kept, colors, chosen_rows, cx)),
        )
}

fn diff_list(
    diff: Arc<Diff>,
    state: &ChangesState,
    kept: &Kept,
    colors: Colors,
    chosen: Chosen,
    cx: &mut Context<Smoke>,
) -> Div {
    let widest = diff.widest;
    let list = Rows::new(&kept.diff_scroll, &diff);
    let bar = select_view::bar(
        &state.lines,
        state.lines.copied(&diff),
        chosen.as_ref().map(|(rows, _)| (list, rows.clone())),
        cx,
    );
    div()
        .debug_selector(|| "changes-diff".into())
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            uniform_list("changes-lines", diff.lines.len(), move |range, _, _| {
                diff.lines
                    .get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(line, at)| {
                        let chosen = chosen.as_ref().filter(|(rows, _)| {
                            // What is not copied is not drawn as chosen.
                            rows.contains(&at) && line.number.is_some()
                        });
                        let colors = chosen.map_or(&colors, |(_, colors)| colors);
                        diff_row(line, at, colors.row(line.kind), chosen.is_some())
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(&kept.diff_scroll)
            .with_width_from_item(Some(widest))
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .size_full(),
        )
        .child(select_view::presses(cx))
        .children(bar)
}

fn diff_row(line: &Line, at: usize, row: &RowColors, chosen: bool) -> AnyElement {
    let label = match line.kind {
        Kind::Added => "Added: ",
        Kind::Removed => "Removed: ",
        Kind::Context | Kind::Hunk | Kind::Note => "",
    };
    let quiet = matches!(line.kind, Kind::Hunk | Kind::Note);
    let tokens = line.tokens.iter().map(|(range, token)| {
        let style = HighlightStyle {
            color: Some(rgb(row.token(*token)).into()),
            ..HighlightStyle::default()
        };
        (range.clone(), style)
    });
    div()
        .id(("changes-line", at))
        .debug_selector(move || format!("changes-line-{at}"))
        .aria_label(format!("{label}{}", line.text))
        .aria_selected(chosen)
        .h(line_height(LINE_HEIGHT))
        .min_w_full()
        .flex()
        .whitespace_nowrap()
        .font_family(CODE_FONT)
        .text_size(drawn(text::BASE))
        .line_height(line_height(LINE_HEIGHT))
        .bg(rgb(row.ground))
        .text_color(rgb(if quiet { row.quiet } else { row.text }))
        .child(
            div()
                .w(px(NUMBER_WIDTH))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_color(rgb(row.quiet))
                .children(line.number.map(|number| number.to_string())),
        )
        .child(
            div()
                .w(px(MARK_WIDTH))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(line.kind.mark()),
        )
        .child(
            div()
                .flex_shrink_0()
                .pr(px(metric::SIDE))
                .child(StyledText::new(line.text.clone()).with_highlights(tokens)),
        )
        .into_any_element()
}
