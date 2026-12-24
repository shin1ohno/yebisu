//! The finder on screen: the field, then one row for each agent, space and
//! host the words mean.
use super::{Found, Key, What, design, groups, page, unix_now};
use crate::{
    app::Smoke,
    shell::{
        HerdrKind,
        sidebar::{agent_icon, icons::Icon, model::HostLink},
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, MouseButton, Rgba, Role, Window, div, prelude::*, px, rgb,
};

const WIDTH: f32 = 640.;
const MARGIN: f32 = 16.;
/// The panel's top edge below the safe area, on a tall window.
const DROP: f32 = 56.;
const ROW: f32 = 52.;
const FIELD: f32 = 52.;

pub(crate) const PLACEHOLDER: &str = "Agent, space or host";
/// Below this panel width a row leaves out the folder.
const FOLDERS: f32 = 480.;

impl Smoke {
    /// Opens the finder; drawn wherever the magnifier is.
    pub(in crate::shell) fn finder_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        design::current().finder.then(|| {
            Icon::Search
                .button("finder-open", "Find an agent, space or host", true)
                .on_click(cx.listener(|this, _, window, cx| this.open_finder(window, cx)))
                .into_any_element()
        })
    }

    pub(crate) fn render_finder(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.actions.palette.session.as_ref()?;
        let picker = session.finder.as_ref()?;
        let (left, top, room, height) = self.palette_usable_viewport(window);
        let width = (room - 2. * MARGIN).min(WIDTH);
        let drop = if height > 600. { DROP } else { MARGIN / 2. };
        let query = session.field.read(cx).query().map(str::to_owned);
        let rows = query.as_deref().map(|query| self.finder_results(query));
        let mut list = div()
            .id("finder-list")
            .debug_selector(|| "finder-list".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .py(px(metric::MENU_PADDING))
            .overflow_y_scroll()
            .track_scroll(&session.scroll);
        let says = |words: String| {
            div()
                .flex_none()
                .p(px(metric::SIDE))
                .text_color(rgb(color::MUTED))
                .child(words)
        };
        match (&rows, &query) {
            (Some(rows), Some(query)) if rows.is_empty() => {
                list = list.child(says(format!("Nothing matches “{query}”.")));
            }
            (Some(rows), _) => {
                let chosen = picker.selected.as_ref();
                let first = rows.first().map(|row| &row.key);
                for row in rows {
                    let chosen = chosen.or(first) == Some(&row.key);
                    list = list.child(self.finder_row(row, chosen, width >= FOLDERS, cx));
                }
            }
            _ => list = list.child(says("That is too long to search for.".into())),
        }
        let list = list.child(self.shell.indicators.finder.thumb());
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(FIELD))
            .pl(px(metric::SIDE))
            .pr(px(metric::SEGMENT_INSET))
            .gap(px(metric::ROW_GAP))
            .border_b_1()
            .border_color(rgb(color::SEPARATOR))
            .child(Icon::Search.draw(color::MUTED))
            .child(div().flex_1().min_w_0().child(session.field.clone()))
            .child(
                div()
                    .id("finder-close")
                    .debug_selector(|| "finder-close".into())
                    .role(Role::Button)
                    .aria_label("Close search")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(metric::TOUCH))
                    .icon_points(text::PAGE_TITLE)
                    .text_color(rgb(color::MUTED))
                    .child("×")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_palette_for(window, cx, "close-button");
                    })),
            );
        let panel = div()
            .id("finder")
            .debug_selector(|| "finder".into())
            .role(Role::Dialog)
            .aria_label("Find an agent, space or host")
            .absolute()
            .left(px(left + (room - width) / 2.))
            .top(px(top + drop))
            .w(px(width))
            .max_h(px(height - drop - MARGIN))
            .flex()
            .flex_col()
            .rounded(px(radius::POPOVER))
            .overflow_hidden()
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(field)
            .children(
                session
                    .notice
                    .clone()
                    .map(|why| says(why).text_color(rgb(color::RED))),
            )
            .child(list);
        Some(
            div()
                .id("finder-backdrop")
                .debug_selector(|| "finder-backdrop".into())
                .role(Role::Button)
                .aria_label("Close search")
                .absolute()
                .inset_0()
                .bg(Rgba::from(tint::SHEET_SCRIM))
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_palette_for(window, cx, "outside");
                        cx.stop_propagation();
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    /// Title and state on the first line, the place on the second.
    fn finder_row(
        &self,
        row: &Found,
        chosen: bool,
        folders: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = row.key.name();
        let selector = name.clone();
        let dot = |ink: u32| {
            div()
                .flex_none()
                .size(px(metric::DOT))
                .rounded_full()
                .bg(rgb(ink))
        };
        let state = |words: String, ink: u32| {
            div()
                .flex_none()
                .text_points(text::SECONDARY)
                .text_color(rgb(ink))
                .child(words)
        };
        let mut place = row.place.clone();
        let mut mark = None;
        let mut icon = None;
        let (lead, word, folder): (Div, Div, &str) = match &row.what {
            What::Agent(member) => {
                let status = member.line.row.status;
                icon = Some(member.line.row.icon.draw(&name, agent_icon::AGENTS));
                match member.lost {
                    Some(at) => {
                        let since = groups::clock(at, unix_now());
                        let word = state(format!("Not live since {since}"), color::MUTED);
                        (page::ring(), word, "")
                    }
                    None => {
                        mark = self.new_mark(member.id());
                        let word = state(status.label().to_owned(), status.label_color())
                            .font_weight(status.label_weight());
                        (dot(status.dot_color()), word, member.folder.as_str())
                    }
                }
            }
            What::Space(space) => {
                place = format!("Space · {place}");
                let (lead, word) = if space.lost {
                    (page::ring(), "Not connected")
                } else {
                    (dot(space.status.dot_color()), "")
                };
                (lead, state(word.to_owned(), color::MUTED), &space.folder)
            }
            What::Host(link) => {
                place = "Host".into();
                match link {
                    HostLink::Connected => (
                        dot(color::GREEN),
                        state("Connected".into(), color::MUTED),
                        "",
                    ),
                    HostLink::Connecting => {
                        (page::ring(), state("Connecting…".into(), color::MUTED), "")
                    }
                    HostLink::Offline(why) => (
                        page::ring(),
                        state(why.label().to_owned(), color::MUTED),
                        "",
                    ),
                }
            }
        };
        if folders && !folder.is_empty() {
            place = format!("{place} · {folder}");
        }
        let lost = matches!(&row.what, What::Agent(member) if member.lost.is_some());
        let herdr = match &row.key {
            Key::Agent(id) if id.kind == HerdrKind::Herdr1 => ", Herdr 1",
            _ => "",
        };
        let spoken = match &row.what {
            What::Agent(member) if member.lost.is_none() => {
                format!(
                    "{}, {}, {place}{herdr}",
                    row.title,
                    member.line.row.status.label()
                )
            }
            _ => format!("{}, {place}{herdr}", row.title),
        };
        let key = row.key.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(spoken)
            .aria_selected(chosen)
            .flex()
            .flex_none()
            .items_center()
            .h(px(ROW))
            .mx(px(metric::MENU_PADDING))
            .px(px(metric::ROW_GAP))
            .gap(px(metric::ROW_GAP))
            .rounded(px(radius::CONTROL))
            .when(chosen, |row| row.bg(Hsla::from(tint::SELECTED)))
            .when(lost, |row| row.text_color(rgb(color::MUTED)))
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(metric::SEGMENT_INSET))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap(px(metric::TIGHT_GAP))
                            .children(icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_points(text::NAME)
                                    .font_weight(weight::MEDIUM)
                                    .child(row.title.clone()),
                            )
                            .children(mark)
                            .child(word),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(place),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.finder_go(&key, window, cx)))
            .into_any_element()
    }
}
