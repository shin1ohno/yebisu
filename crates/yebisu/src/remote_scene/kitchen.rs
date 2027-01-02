//! Pictures that need something first that can take long: outlines, large
//! pictures, large turned masks. A worker makes it, and the one before stays on
//! the screen until then. So neither does the UI thread wait, nor does a picture
//! appear without its parts.
//!
//! One worker at a time, and one picture of each window behind it: the newest.
//! The host learns of a picture when it was painted, so it waits as well.
use super::{RemoteSurface, textures::Made};
use gpui::{Context, Task, Window};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use yebisu_scene_client::Shown;

#[derive(Default)]
pub(super) struct Kitchen {
    making: Option<Making>,
    /// At most one of each window.
    waiting: Vec<Shown>,
}

/// What a worker makes now, and the pictures that wait for it.
struct Making {
    pictures: Vec<Shown>,
    stop: Arc<AtomicBool>,
    _done: Task<()>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Kitchen {
    /// A newer picture of a window takes the place of the one that waits.
    fn queue(&mut self, shown: Shown) {
        if let Some(old) = self
            .waiting
            .iter_mut()
            .find(|old| old.window() == shown.window())
        {
            shown.replaces(old);
            *old = shown;
        } else {
            self.waiting.push(shown);
        }
    }

    #[cfg(test)]
    pub(super) const fn is_making(&self) -> bool {
        self.making.is_some()
    }
}

impl RemoteSurface {
    /// Shows `pictures`, at once if nothing has to be made for them.
    pub(super) fn serve(
        &mut self,
        pictures: Vec<Shown>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for shown in pictures {
            self.kitchen.queue(shown);
        }
        if self.kitchen.making.is_some() {
            return;
        }
        let pictures = std::mem::take(&mut self.kitchen.waiting);
        // A window that is seen again may have lost what was made for it.
        let on_screen = self.screen.layers().iter().map(AsRef::as_ref);
        let order = self.store.order(
            pictures
                .iter()
                .chain(on_screen)
                .map(|shown| (shown.scene(), shown.epoch())),
        );
        if order.is_empty() {
            self.screen.add(pictures);
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let work = cx
            .background_executor()
            .spawn(async move { order.make(&stopped) });
        let done = cx.spawn_in(window, async move |weak, cx| {
            let made = work.await;
            let _closed = weak.update_in(cx, |this, window, cx| this.served(made, window, cx));
        });
        self.kitchen.making = Some(Making {
            pictures,
            stop,
            _done: done,
        });
    }

    fn served(&mut self, made: Made, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut making) = self.kitchen.making.take() else {
            return;
        };
        self.store.put(made);
        self.screen.add(std::mem::take(&mut making.pictures));
        if !self.kitchen.waiting.is_empty() {
            self.serve(Vec::new(), window, cx);
        }
        self.look(window, cx);
    }
}
