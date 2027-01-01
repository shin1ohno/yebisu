//! One entry: what it is, what it does on the host, and what can be done with it.
use super::{
    Gallery, Place,
    look::Look,
    model::{About, Deed, Entry, Known, Model},
    parts::{self, Tone},
    picture, setup, words,
};
use crate::shell::{
    style::{metric, radius, text, weight},
    text_size::TextPoints as _,
};
use gpui::{AnyElement, Context, ObjectFit, Role, StyledImage as _, div, img, prelude::*, px, rgb};
use yebisu_scene_wire::{GalleryItem, GalleryStep};

/// The place of a picture, so that nothing jumps when it comes.
const PICTURE: f32 = 260.0;

/// What a button of the page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Install,
    Open,
    Close,
    Update,
    Stop,
    Start,
    Remove,
    /// Steps of its setup failed, or wait for an approval.
    SetUp,
}

impl Act {
    const fn label(self) -> &'static str {
        match self {
            Self::Install => "Install…",
            Self::Open => "Open",
            Self::Close => "Close It",
            Self::Update => "Update…",
            Self::Stop => "Stop",
            Self::Start => "Start",
            Self::Remove => "Remove…",
            Self::SetUp => "Set Up Again…",
        }
    }

    const fn id(self) -> &'static str {
        match self {
            Self::Install => "gallery-install",
            Self::Open => "gallery-open",
            Self::Close => "gallery-close-it",
            Self::Update => "gallery-update",
            Self::Stop => "gallery-stop",
            Self::Start => "gallery-start",
            Self::Remove => "gallery-remove",
            Self::SetUp => "gallery-set-up",
        }
    }

    fn of(self, model: &mut Model) {
        match self {
            // The host asks for the approval of anything that is new.
            Self::Install | Self::Update | Self::SetUp => model.begin(Deed::Install),
            Self::Open => model.begin(Deed::Open { way: 0 }),
            Self::Close => model.begin(Deed::Close),
            Self::Stop => model.begin(Deed::Stop),
            Self::Start => model.begin(Deed::Start),
            Self::Remove => model.ask_to_remove(),
        }
    }
}

/// What can be done with an entry now, the likeliest first.
fn acts(item: &GalleryItem, steps: &[GalleryStep], all_stopped: bool) -> Vec<Act> {
    if !item.installed {
        return vec![Act::Install];
    }
    let mut acts = Vec::new();
    if item.stopped && !all_stopped {
        acts.push(Act::Start);
    } else if !all_stopped {
        acts.push(Act::Open);
        if item.open {
            acts.push(Act::Close);
        }
    }
    if item.update {
        acts.push(Act::Update);
    } else if !setup::obstacles(steps, "").is_empty() {
        acts.push(Act::SetUp);
    }
    if !item.stopped && !all_stopped {
        acts.push(Act::Stop);
    }
    acts.push(Act::Remove);
    acts
}

impl Gallery {
    pub(super) fn render_page(
        &self,
        place: &Place,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = div()
            .id("gallery-page")
            .debug_selector(|| "gallery-page".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(self.page_thumb.handle())
            .p(px(metric::SIDE))
            .flex()
            .flex_col()
            .gap(px(metric::SIDE));
        let Some(entry) = &self.model.entry else {
            let words = format!(
                "Choose an entry to see what it is, and what it does on {}.",
                self.host
            );
            return page
                .items_center()
                .justify_center()
                .text_color(rgb(look.muted))
                .child(words)
                .into_any_element();
        };
        let item = &entry.item;
        let stars = (item.stars > 0).then(|| format!(" · ★ {}", item.stars));
        let title = div()
            .flex()
            .flex_col()
            .gap(px(metric::TIGHT_GAP))
            .child(
                div()
                    .id("gallery-name")
                    .debug_selector(|| "gallery-name".into())
                    .role(Role::Heading)
                    .text_points(text::PAGE_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(item.name.clone()),
            )
            .child(div().text_color(rgb(look.muted)).child(format!(
                "{}{}",
                words::origin(item),
                stars.unwrap_or_default()
            )));
        // The list says it otherwise, and is not on the screen here.
        let is_cut_off = !place.is_wide && !self.model.is_online();
        page.child(title)
            .children(is_cut_off.then(|| self.offline(look, cx)))
            .child(self.render_acts(entry, look, cx))
            .children(self.render_news(entry, look))
            .children(self.render_about(entry, look, cx))
            .child(self.page_thumb.thumb())
            .into_any_element()
    }

    fn render_acts(&self, entry: &Entry, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let is_free = self.model.is_free();
        let all_stopped = self.model.shelf.stopped;
        let steps = match &entry.about {
            About::Known(known) => known.facts.steps.as_slice(),
            About::Reading(_) | About::Failed(_) => &[],
        };
        let acts = acts(&entry.item, steps, all_stopped);
        let first = acts.first().copied();
        let buttons = acts.into_iter().map(|act| {
            let tone = match act {
                Act::Remove | Act::Stop => Tone::Danger,
                _ if Some(act) == first => Tone::Main,
                _ => Tone::Usual,
            };
            let mark = match act {
                Act::Install | Act::Update => {
                    crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_INSTALL, act.label())
                }
                Act::Open => crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_OPEN_IT, act.label()),
                Act::Remove => crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_REMOVE, act.label()),
                _ => None,
            };
            parts::button(act.id(), act.label(), tone, is_free, look)
                .when(is_free, |button| {
                    button.on_click(cx.listener(move |this, _, window, cx| {
                        this.change(window, cx, |model| act.of(model));
                    }))
                })
                .children(mark)
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(metric::INLINE_GAP))
            .children(buttons);
        // The first way is behind "Open".
        let is_loaded = entry.item.installed && !entry.item.stopped && !all_stopped;
        let ways = entry.ways.iter().enumerate();
        let ways = ways.filter(|_| is_loaded && entry.ways.len() > 1);
        let ways = ways.map(|(way, words)| {
            let deed = Deed::Open {
                way: u16::try_from(way).unwrap_or(u16::MAX),
            };
            parts::button(
                ("gallery-way", way),
                words::line(words),
                Tone::Usual,
                is_free,
                look,
            )
            .when(is_free, |button| {
                button.on_click(cx.listener(move |this, _, window, cx| {
                    let deed = deed.clone();
                    this.change(window, cx, |model| model.begin(deed));
                }))
            })
        });
        let ways: Vec<_> = ways.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(buttons)
            .when(!ways.is_empty(), |acts| {
                acts.child(parts::heading("WAYS TO OPEN IT", look)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(metric::INLINE_GAP))
                        .children(ways),
                )
            })
            .into_any_element()
    }

    /// What came of what the person did, and what stands in the way.
    fn render_news(&self, entry: &Entry, look: &Look) -> Vec<AnyElement> {
        let host = &self.host;
        let mut news = Vec::new();
        let work = self.model.work.as_ref();
        if let Some(work) = work.filter(|work| work.key == entry.item.key) {
            let words = format!("{}…", work.words);
            news.push(
                div()
                    .id("gallery-work")
                    .debug_selector(|| "gallery-work".into())
                    .role(Role::Status)
                    .text_color(rgb(look.muted))
                    .child(words)
                    .into_any_element(),
            );
        }
        if let Some(why) = &entry.failed {
            let title = "It was not done.";
            let words = [why.clone()];
            news.push(parts::notes("gallery-refused", title, words, look.red).into_any_element());
        }
        if !entry.notes.is_empty() {
            let title = format!("{host} says");
            let words = entry.notes.clone();
            news.push(parts::notes("gallery-said", title, words, look.yellow).into_any_element());
        }
        if entry.item.installed && self.model.shelf.stopped {
            let title = format!("The mods of the gallery are stopped on {host}.");
            let words = ["“Start Again” below brings it back as it was.".to_owned()];
            news.push(parts::notes("gallery-off", title, words, look.yellow).into_any_element());
        }
        if let About::Known(known) = &entry.about {
            let why = words::obstacles(&entry.item, &known.facts, host);
            if !why.is_empty() {
                let title = format!("It does not work fully on {host} yet.");
                news.push(
                    parts::notes("gallery-obstacles", title, why, look.yellow).into_any_element(),
                );
            }
        }
        news
    }

    fn render_about(&self, entry: &Entry, look: &Look, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let summary = |words: &str| div().child(words.to_owned()).into_any_element();
        let known = match &entry.about {
            About::Known(known) => known,
            About::Reading(words) => {
                let words = if words.is_empty() {
                    format!("{} reads its files. Nothing of it runs.", self.host)
                } else {
                    format!("{words}…")
                };
                let words = if self.model.is_online() {
                    words
                } else {
                    "What it does can be read when the host is back.".to_owned()
                };
                return vec![
                    summary(&entry.item.summary),
                    div()
                        .id("gallery-reading")
                        .debug_selector(|| "gallery-reading".into())
                        .role(Role::Status)
                        .text_color(rgb(look.muted))
                        .child(words)
                        .into_any_element(),
                ];
            }
            About::Failed(why) => {
                let title = format!("{} cannot read it.", self.host);
                let again = parts::button(
                    "gallery-read-again",
                    "Try Again",
                    Tone::Usual,
                    self.model.is_online(),
                    look,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.change(window, cx, Model::read_again);
                }));
                return vec![
                    summary(&entry.item.summary),
                    parts::notes("gallery-unread", title, [why.clone()], look.red)
                        .child(div().flex().child(again))
                        .into_any_element(),
                ];
            }
        };
        let Known { text, needs, facts } = known;
        let text = if text.is_empty() {
            &entry.item.summary
        } else {
            text
        };
        let mut about: Vec<_> = self.render_picture(entry, look).into_iter().collect();
        about.push(summary(text));
        about.push(section(
            parts::heading(format!("WHAT IT DOES ON {}", self.host), look),
            parts::sentences("gallery-needs", needs),
        ));
        let place = setup::Place::Page;
        about.extend(setup::sections(facts, &self.host, place, look));
        about.push(section(
            parts::heading("READ FROM ITS FILES", look),
            self.facts(facts, look, cx),
        ));
        about.push(
            div()
                .text_points(text::SECONDARY)
                .text_color(rgb(look.muted))
                .child("This is what reading tells. Its code can do more than that.")
                .into_any_element(),
        );
        // A try that went wrong stands among the reasons above.
        let tried = &entry.item.tried;
        if !tried.is_empty() && !words::is_failure(tried) {
            let words = format!("{} tried it: {tried}", self.host);
            about.push(
                div()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(look.muted))
                    .child(words)
                    .into_any_element(),
            );
        }
        about
    }

    fn render_picture(&self, entry: &Entry, look: &Look) -> Option<AnyElement> {
        let place = div()
            .id("gallery-picture")
            .debug_selector(|| "gallery-picture".into())
            .role(Role::Image)
            .aria_label(format!("Picture of {}", entry.item.name))
            .flex_none()
            .w_full()
            .h(px(PICTURE))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px(radius::CARD))
            .bg(rgb(look.field))
            .text_color(rgb(look.muted));
        let image = self.picture.as_ref();
        let image = image.filter(|(path, _)| path == entry.picture.path());
        let place = match (image, entry.picture.look()) {
            (Some((_, image)), _) => place.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            (None, picture::Look::None) => return None,
            (None, picture::Look::Broken) => place.child("Its picture cannot be shown."),
            (None, _) => place.child("Loading its picture…"),
        };
        Some(place.into_any_element())
    }
}

fn section(heading: AnyElement, body: AnyElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(metric::INLINE_GAP))
        .child(heading)
        .child(body)
        .into_any_element()
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
