//! In a build without the feature `gallery-list` there is no gallery: nothing here
//! draws, asks or names one. `gallery.rs` beside it is the other half.
use super::RemoteSurface;
use gpui::{AnyElement, App, Context, Window};
use yebisu_scene_wire::HostControl;

impl RemoteSurface {
    pub(super) const fn gallery_is_shown(&self) -> bool {
        false
    }

    pub(super) const fn gallery_hears(&self, _: &HostControl, _: &Context<Self>) -> bool {
        false
    }

    pub(super) const fn gallery_follows(&self, _: &Context<Self>) {}

    pub(super) const fn gallery_takes_keys(&self, _: &Window, _: &Context<Self>) -> bool {
        false
    }

    pub(super) const fn gallery_has_focus(&self, _: &Window, _: &Context<Self>) -> bool {
        false
    }

    pub(super) const fn cover_gallery(&self, _: bool, _: &Context<Self>) {}

    pub(super) const fn gallery_asks(&self, _: &Context<Self>) -> bool {
        false
    }

    pub(super) const fn close_gallery(&self, _: &Window, _: &Context<Self>) {}

    pub(super) const fn gallery_button(&self, _: &Context<Self>) -> Option<AnyElement> {
        None
    }

    pub(super) const fn render_gallery(&self, _: &Context<Self>) -> Option<AnyElement> {
        None
    }

    pub(super) const fn gallery_report(&self, _: &App) -> serde_json::Value {
        serde_json::Value::Null
    }
}
