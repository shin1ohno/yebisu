//! Keeps the selected tab on screen (issues #1779, #2113 of the official
//! app). The strip scrolls to it when it is selected or moves. When a name
//! or the row's width changes, it scrolls only if the selected tab was
//! wholly on screen: a strip the user swiped away stays where it is.
use super::TabEntry;
use crate::app::Smoke;
use gpui::{Context, ScrollHandle};
use std::cell::Cell;

/// Scrolls a list to one of its rows. GPUI scrolls with the list's bounds of
/// the frame before, so the row is asked for once more in the next frame.
#[derive(Debug, Default)]
pub(crate) struct Reveal(Cell<Option<(usize, bool)>>);

impl Reveal {
    pub(crate) fn ask(&self, row: usize) {
        self.0.set(Some((row, true)));
    }

    /// While the list is drawn: scrolls to the row asked for, if any.
    pub(crate) fn apply(&self, handle: &ScrollHandle, cx: &mut Context<Smoke>) {
        let Some((row, again)) = self.0.take() else {
            return;
        };
        handle.scroll_to_item(row);
        if again {
            self.0.set(Some((row, false)));
            let view = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = view.update(cx, |_, cx| cx.notify());
            });
        }
    }
}

/// What the strip last drew: a change of it may ask for the selected tab.
#[derive(Debug, PartialEq)]
struct Drawn {
    host: String,
    tab: String,
    index: usize,
    names: Vec<String>,
    width: f32,
}

#[derive(Debug, Default)]
pub(crate) struct TabStrip {
    handle: ScrollHandle,
    reveal: Reveal,
    drawn: Option<Drawn>,
}

impl TabStrip {
    pub(super) fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// Called with the tabs about to be drawn in a row `width` wide.
    pub(super) fn follow(
        &mut self,
        host: &str,
        tabs: &[TabEntry],
        width: f32,
        cx: &mut Context<Smoke>,
    ) {
        let selected = tabs.iter().position(|(_, _, focused)| *focused);
        let next = selected.map(|index| Drawn {
            host: host.to_owned(),
            tab: tabs[index].0.clone(),
            index,
            names: tabs.iter().map(|(_, name, _)| name.clone()).collect(),
            width,
        });
        if let Some(next) = &next
            && self.drawn.as_ref() != Some(next)
        {
            let same = self.drawn.as_ref().is_some_and(|drawn| {
                (&drawn.host, &drawn.tab, drawn.index) == (&next.host, &next.tab, next.index)
            });
            if !same || self.on_screen(next.index) {
                self.reveal.ask(next.index);
            }
        }
        self.drawn = next;
        self.reveal.apply(&self.handle, cx);
    }

    /// Whether the tab was wholly on screen in the last frame.
    fn on_screen(&self, index: usize) -> bool {
        let strip = self.handle.bounds();
        let left = self.handle.offset().x;
        self.handle.bounds_for_item(index).is_some_and(|tab| {
            let slack = gpui::px(0.5);
            tab.left() + left >= strip.left() - slack && tab.right() + left <= strip.right() + slack
        })
    }
}
