//! Search Everything as drawn: the field, what narrows the list, how far the
//! search is, and a list that lays out only the rows on the screen.
use super::{
    cover::Area,
    parts::{self, Glyph},
    search::Since,
    status::{self, Tone},
    words,
};
use crate::{
    app::Smoke,
    qa_ax::ids,
    recordings::search::Hit,
    shell::{
        style::{color, metric, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, DispatchPhase, Entity, FontWeight, HighlightStyle, MouseButton,
    MouseDownEvent, Rgba, Role, ScrollEvent, ScrollSource, SharedString, StyledText,
    TouchDragEvent, TouchPhase, Window, canvas, div, prelude::*, px, rgb, uniform_list,
};
use std::{ops::Range, sync::Arc};

/// Every row, so that the list knows where each one is without drawing it.
pub(super) const ROW: f32 = 60.;
/// Characters shown before the match, so that it is on every row's screen.
const BEFORE: usize = 28;
const BEFORE_COMPACT: usize = 10;
/// Characters of one row at most.
const SHOWN: usize = 240;

/// Tells the search of every press when it begins. A tap becomes a click only
/// when the finger goes up, and by then another hit can stand there.
fn watch_presses(search: Entity<Smoke>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let touched = search.clone();
            window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.phase == TouchPhase::Started {
                    let at = event.start_position;
                    touched.update(cx, |this, _| this.press_hit_at(at));
                }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                // The one that a tap is made of comes too late.
                let counts = event.button == MouseButton::Left && !window.last_input_was_touch();
                if phase == DispatchPhase::Capture && counts {
                    let at = event.position;
                    search.update(cx, |this, _| this.press_hit_at(at));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// A line cut around its match: what is drawn, and where the match is in it.
pub(super) fn cut(text: &str, range: Range<usize>, before: usize) -> (String, Range<usize>) {
    let start = floor(text, range.start);
    let end = floor(text, range.end.max(range.start)).max(start);
    let lead: Vec<char> = text[..start].chars().rev().take(before + 1).collect();
    let mut out = String::new();
    if lead.len() > before {
        out.push('…');
    }
    // A gutter of blanks says nothing.
    let lead: String = lead.into_iter().take(before).rev().collect();
    out.push_str(&words::clean(lead.trim_start()));
    let from = out.len();
    out.push_str(&words::clean(&text[start..end]));
    let to = out.len();
    let rest: String = text[end..].chars().take(SHOWN).collect();
    out.push_str(&words::clean(rest.trim_end()));
    (out, from..to)
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

impl Smoke {
    pub(super) fn render_search(&mut self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let search = &self.shell.night.search;
        let Some(field) = search.field().cloned() else {
            return div().into_any_element();
        };
        let empty = search.query.is_empty();
        let head = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .px(px(area.side()))
            .pt(px(metric::GAP))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::TIGHT_GAP))
                    .child(div().flex_1().min_w_0().child(field))
                    .when(!empty, |row| {
                        row.child(
                            parts::icon("night-query-clear", Glyph::Clear, "Clear the search")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.search_for("", window, cx);
                                }))
                                .children(crate::qa_ax::mark(ids::SEARCH_CLEAR, "Clear")),
                        )
                    }),
            )
            .child(self.search_choices(cx))
            .child(
                div()
                    .id("night-search-state")
                    .debug_selector(|| "night-search-state".into())
                    .role(Role::Status)
                    .relative()
                    .min_h(px(metric::HEADING_ROW))
                    .flex()
                    .items_center()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(self.search_state())
                    .children(crate::qa_ax::mark(ids::SEARCH_STATE, "Search state")),
            );
        div()
            .id("night-search")
            .debug_selector(|| "night-search".into())
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .child(if empty {
                self.search_start(area, cx)
            } else {
                self.search_hits(area, cx)
            })
            .into_any_element()
    }

    /// The hosts and the times to choose from, in one row that scrolls.
    fn search_choices(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.shell.night;
        let mut row = div()
            .id("night-search-choices")
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .overflow_x_scroll();
        for (index, since) in Since::ALL.into_iter().enumerate() {
            row = row.child(
                parts::chip(
                    ("night-since", index),
                    since.label(),
                    view.search.since == since,
                )
                .debug_selector(move || format!("night-since-{index}"))
                .on_click(cx.listener(move |this, _, _, cx| this.narrow_to_time(since, cx))),
            );
        }
        // One host is no choice.
        if view.state.hosts.len() > 1 {
            row = row.child(
                div()
                    .w(px(metric::LINE))
                    .h(px(metric::HEADING_ROW))
                    .flex_shrink_0()
                    .bg(rgb(color::SEPARATOR)),
            );
            row = row.child(
                parts::chip("night-host-all", "All hosts", view.search.host.is_none())
                    .debug_selector(|| "night-host-all".into())
                    .on_click(cx.listener(|this, _, _, cx| this.narrow_to_host(None, cx))),
            );
            for (index, host) in view.state.hosts.iter().enumerate() {
                let target: Arc<str> = host.target.as_str().into();
                let chosen = view.search.host.as_ref() == Some(&target);
                row = row.child(
                    parts::chip(("night-host", index), words::clean(&host.name), chosen)
                        .debug_selector(move || format!("night-host-{index}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.narrow_to_host(Some(Arc::clone(&target)), cx);
                        })),
                );
            }
        }
        row.into_any_element()
    }

    /// How many places there are, and what was not searched.
    pub(super) fn search_state(&self) -> String {
        let view = &self.shell.night;
        if let Some(why) = status::shelf(view.state.shelf) {
            return why.into();
        }
        let search = &view.search;
        if search.query.is_empty() {
            return "Finds every word any terminal has shown, also without a connection".into();
        }
        let Some(found) = &search.found else {
            return "Searching…".into();
        };
        let listed = search.rows.len();
        let mut parts = vec![match (listed, found.more) {
            (1, false) => "1 place".to_owned(),
            (listed, more) if !more || search.waiting() => format!("{listed} places"),
            (listed, _) => format!("The newest {listed} places; there are more"),
        }];
        if search.waiting() {
            parts.push("searching…".into());
        } else if !found.complete {
            parts.push("searching older text…".into());
        } else {
            parts.push(format!("{} ms", found.took.as_millis()));
        }
        if found.damaged > 0 {
            parts.push(format!(
                "{} did not read",
                words::many(found.damaged, "file")
            ));
        }
        parts.extend(self.search_lacks());
        parts.join(" · ")
    }

    /// What the hosts that are searched have and this iPad does not.
    fn search_lacks(&self) -> Vec<String> {
        let view = &self.shell.night;
        let narrowed = view.search.host.as_deref();
        let hosts = view.state.hosts.iter();
        let hosts = hosts.filter(|host| narrowed.is_none_or(|target| host.target == target));
        hosts
            .filter_map(|host| status::text_lack(host, view.now(), view.zone))
            .collect()
    }

    /// Before anything is typed: earlier queries, and what is searched.
    fn search_start(&self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.shell.night;
        let mut list = div()
            .id("night-recent")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(area.side()))
            .flex()
            .flex_col();
        for words in self.search_lacks() {
            list = list.child(parts::note(words, Tone::Bad));
        }
        let recent = view.feed.recent(&self.recordings);
        if !recent.is_empty() {
            list = list.child(parts::heading("RECENT", color::MUTED));
        }
        for (index, query) in recent.iter().enumerate() {
            let again = query.clone();
            list = list.child(
                parts::control(("night-recent", index), format!("Search for {query} again"))
                    .debug_selector(move || format!("night-recent-{index}"))
                    .justify_start()
                    .child(div().truncate().child(query.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search_for(&again, window, cx);
                    })),
            );
        }
        list.into_any_element()
    }

    fn search_hits(&self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let search = &self.shell.night.search;
        let count = search.rows.len();
        if count == 0 {
            let done = !search.waiting() && search.found.as_ref().is_some_and(|f| f.complete);
            let is_whole = self.search_lacks().is_empty();
            let words = match (done, search.narrowed()) {
                (false, _) => "",
                (true, true) => "Nothing here with this host and time.",
                (true, false) if !is_whole => "Not found in the text that is on this iPad.",
                (true, false) => "No terminal has shown this, as far as it was recorded.",
            };
            return div()
                .id("night-no-hits")
                .debug_selector(|| "night-no-hits".into())
                .flex_1()
                .p(px(area.side()))
                .text_color(rgb(color::MUTED))
                .child(words)
                .into_any_element();
        }
        div()
            .id("night-hits-frame")
            .debug_selector(|| "night-hits".into())
            .flex_1()
            .min_h_0()
            .border_t_1()
            .border_color(rgb(color::RAISED))
            .child(
                uniform_list(
                    "night-hits",
                    count,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        range
                            .map(|row| this.hit_row(row, area, window, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&search.list),
            )
            .child(watch_presses(cx.entity()))
            // Who reads the list wants to see it: a finger on it puts the
            // software keyboard away, and the field keeps the keys.
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, _| {
                this.release_hit();
                if event.source == ScrollSource::Touch {
                    window.dismiss_virtual_keyboard();
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.release_hit()),
            )
            .into_any_element()
    }

    fn hit_row(
        &self,
        row: usize,
        area: Area,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = &self.shell.night;
        let Some(hit) = view.search.hit(row) else {
            return div().h(px(ROW)).into_any_element();
        };
        let before = if area.compact { BEFORE_COMPACT } else { BEFORE };
        let (line, range) = cut(&hit.text, hit.range.clone(), before);
        let (whose, at) = self.hit_place(hit);
        let spoken: SharedString = format!("{line}. {whose}, {at}").into();
        let mark = HighlightStyle {
            background_color: Some(Rgba::from(tint::SELECTION).into()),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let face = self.terminal.font.family.clone();
        div()
            .id(("night-hit", row))
            .debug_selector(move || format!("night-hit-{row}"))
            .role(Role::Button)
            .aria_label(spoken)
            .relative()
            .w_full()
            .h(px(ROW))
            .px(px(area.side()))
            .flex()
            .flex_col()
            .justify_center()
            .overflow_hidden()
            .border_b_1()
            .border_color(rgb(color::SURFACE))
            .when(row == view.search.chosen, |line| {
                line.bg::<Rgba>(tint::CURRENT_ROW.into())
            })
            .hover(|line| line.bg(rgb(color::RAISED)))
            .child(
                div()
                    .truncate()
                    .font_family(face)
                    .child(StyledText::new(line).with_highlights([(range, mark)])),
            )
            .child(
                div()
                    .flex()
                    .gap(px(metric::INLINE_GAP))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(div().flex_1().min_w_0().truncate().child(whose))
                    .child(div().flex_shrink_0().font_weight(weight::MEDIUM).child(at)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_pressed(row, window, cx)))
            .children(
                (row == 0)
                    .then(|| crate::qa_ax::mark(ids::SEARCH_HIT_FIRST, "First hit"))
                    .flatten(),
            )
            .into_any_element()
    }

    /// Whose line it is and when it was shown.
    fn hit_place(&self, hit: &Hit) -> (String, String) {
        let view = &self.shell.night;
        let mut whose = vec![if hit.name.is_empty() {
            status::unnamed(hit.origin).to_owned()
        } else {
            words::clean(&hit.name)
        }];
        if !hit.program.is_empty() && hit.program != hit.name {
            whose.push(words::clean(&hit.program));
        }
        if view.state.hosts.len() > 1 {
            let name = view
                .state
                .hosts
                .iter()
                .find(|host| host.target == *hit.target)
                .map_or(&*hit.target, |host| host.name.as_str());
            whose.push(words::clean(name));
        }
        if !hit.replayable {
            whose.push("text only".into());
        }
        (whose.join(" · "), view.zone.near(hit.at, view.now()))
    }
}
