//! The host's gallery over its window (`crate::gallery`), in builds that have it.
//! It uses the window's link, because the host takes one client at a time. While
//! it is shown, the window below hears neither fingers nor keys.
use super::RemoteSurface;
use crate::{
    gallery::{Gallery, GalleryEvent, Line},
    shell::style::{color, metric},
};
use gpui::{
    AnyElement, AnyView, App, Context, Entity, StyleRefinement, Subscription, Window, prelude::*,
    px, rgb,
};
use yebisu_scene_client::Link;
use yebisu_scene_wire::HostControl;

const OPEN: &str = "Gallery";

struct Open {
    gallery: Entity<Gallery>,
    _events: [Subscription; 2],
}

/// Made when the person first asks for it, and kept until the window closes.
#[derive(Default)]
pub(super) struct Slot {
    open: Option<Open>,
    is_shown: bool,
}

impl RemoteSurface {
    pub(super) const fn gallery_is_shown(&self) -> bool {
        self.gallery.is_shown
    }

    /// The one way to the gallery.
    pub(super) fn gallery_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let button = crate::settings_sheet::button("remote-gallery", OPEN, true)
            .relative()
            .flex()
            .items_center()
            .py_0()
            .h(px(super::chrome::BAR))
            .border_0()
            .px(px(metric::SMALL_INSET))
            .text_color(rgb(color::ACCENT))
            .on_click(cx.listener(|this, _, window, cx| this.show_gallery(window, cx)))
            .children(crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_OPEN, OPEN));
        Some(button.into_any_element())
    }

    pub(super) fn show_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go(cx);
        if self.gallery.open.is_none() {
            let host = self.host.clone();
            let gallery = cx.new(|cx| Gallery::new(host, window, cx));
            let events =
                cx.subscribe_in(&gallery, window, |this, _, event, window, cx| match event {
                    GalleryEvent::Hide => this.hide_gallery(window, cx),
                    GalleryEvent::Retry => this.retry(cx),
                    GalleryEvent::Notice(text) => this.note(text.clone(), cx),
                    GalleryEvent::Link(address) => this.ask_to_open(address.clone(), window, cx),
                });
            let answers = cx.observe(&gallery, |this, _, cx| this.release_note(cx));
            self.gallery.open = Some(Open {
                gallery,
                _events: [events, answers],
            });
        }
        self.gallery.is_shown = true;
        if let Some(open) = &self.gallery.open {
            open.gallery
                .update(cx, |gallery, cx| gallery.show(window, cx));
        }
        self.gallery_follows(cx);
        self.follow_keyboard(window);
        cx.notify();
    }

    pub(super) fn hide_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery.is_shown = false;
        if let Some(open) = &self.gallery.open {
            open.gallery.update(cx, |gallery, _| gallery.hide());
        }
        self.release_note(cx);
        self.take_keys(window, cx);
    }

    /// Hands over something of the host. False if the gallery does not want it.
    pub(super) fn gallery_hears(&mut self, control: &HostControl, cx: &mut Context<Self>) -> bool {
        let Some(open) = &self.gallery.open else {
            return false;
        };
        open.gallery
            .update(cx, |gallery, cx| gallery.hear(control, cx))
    }

    /// Tells the gallery which connection takes its questions, and why there is
    /// none.
    pub(super) fn gallery_follows(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.gallery.open else {
            return;
        };
        let uplink = self.link.as_ref().and_then(Link::uplink);
        let trouble = if uplink.is_some() {
            None
        } else {
            self.trouble()
        };
        let line = Line {
            again: trouble.as_ref().is_some_and(|(_, again)| *again),
            trouble: trouble.map(|(words, _)| words),
            said: self.notice.said.clone(),
        };
        open.gallery
            .update(cx, |gallery, cx| gallery.follow(uplink, line, cx));
    }

    pub(super) fn gallery_takes_keys(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.gallery.open.as_ref().filter(|_| self.gallery.is_shown) else {
            return false;
        };
        open.gallery
            .update(cx, |gallery, cx| gallery.take_keys(window, cx));
        true
    }

    pub(super) fn gallery_has_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        let open = self.gallery.open.as_ref().filter(|_| self.gallery.is_shown);
        open.is_some_and(|open| open.gallery.read(cx).has_focus(window, cx))
    }

    /// Whether it asks the person something.
    pub(super) fn gallery_asks(&self, cx: &Context<Self>) -> bool {
        let open = self.gallery.open.as_ref().filter(|_| self.gallery.is_shown);
        open.is_some_and(|open| open.gallery.read(cx).asks())
    }

    /// A question of the host lies over it, or does no longer.
    pub(super) fn cover_gallery(&self, is_covered: bool, cx: &mut Context<Self>) {
        if let Some(open) = &self.gallery.open {
            open.gallery
                .update(cx, |gallery, cx| gallery.cover(is_covered, cx));
        }
    }

    pub(super) fn close_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery.is_shown = false;
        if let Some(open) = self.gallery.open.take() {
            open.gallery.update(cx, |gallery, _| gallery.close(window));
        }
    }

    pub(super) fn render_gallery(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self
            .gallery
            .open
            .as_ref()
            .filter(|_| self.gallery.is_shown)?;
        let around = self.around;
        let is_new = open
            .gallery
            .update(cx, |gallery, _| gallery.set_around(around));
        // The marks of the Simulator's checks are collected while painting.
        if is_new || crate::qa_ax::enabled() {
            return Some(open.gallery.clone().into_any_element());
        }
        // The window behind it may go on moving; the gallery is drawn again only
        // when it is another one.
        let whole = StyleRefinement::default().absolute().size_full();
        let whole = whole.top_0().left_0();
        Some(
            AnyView::from(open.gallery.clone())
                .cached(whole)
                .into_any_element(),
        )
    }

    pub(super) fn gallery_report(&self, cx: &App) -> serde_json::Value {
        let open = self.gallery.open.as_ref();
        open.map_or(serde_json::Value::Null, |open| {
            open.gallery.read(cx).report()
        })
    }
}

/// What tests of the gallery ask.
#[cfg(test)]
impl RemoteSurface {
    pub(crate) fn gallery(&self) -> Option<&Entity<Gallery>> {
        self.gallery.open.as_ref().map(|open| &open.gallery)
    }

    pub(crate) fn gallery_is_covered(&self) -> bool {
        self.gallery.is_shown && self.gate.is_open()
    }
}
