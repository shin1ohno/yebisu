//! A picture node: the picture once it is here, and until then its place.
use super::look::named;
use crate::{
    mod_view::{
        SceneNode,
        pictures::{Pictures, Shown},
    },
    shell::style::{color, radius},
};
use gpui::{Div, Stateful, canvas, div, prelude::*, px, rgb};

pub(super) fn draw(
    mut element: Stateful<Div>,
    index: usize,
    node: &SceneNode,
    pictures: &Pictures,
) -> Stateful<Div> {
    let Some(picture) = node.look.picture.clone() else {
        return element;
    };
    let (style, asset) = (node.style, picture.asset.as_ref());
    let shown = pictures.shown(index);
    if let Some((width, height)) = asset.map(|asset| asset.size()) {
        // Without a size it is as large as its pixels, and no wider than its
        // place; with one side, the other follows.
        element = match (style.width, style.height) {
            _ if style.fill || style.grow || style.full_width && style.height.is_some() => element,
            (Some(_), Some(_)) => element,
            (Some(wide), None) => element.h(px(wide * height / width)),
            (None, Some(high)) => element.w(px(high * width / height)),
            (None, None) => element.max_w_full().w(px(width)).h(px(height)),
        };
    }
    match shown {
        Shown::Picture => {
            let pictures = pictures.clone();
            let paint = canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| pictures.paint(index, &picture, bounds, window, cx),
            );
            element.child(paint.size_full())
        }
        Shown::Coming => element
            .debug_selector(move || format!("mod-picture-coming-{index}"))
            .rounded(radius::of(radius::BADGE))
            .bg(rgb(color::SURFACE)),
        // Never its address: the words are the mod's own.
        Shown::Missing => {
            let words = node.look.label.clone().or_else(|| node.text.clone());
            let words = words.unwrap_or_else(|| "Picture not available".into());
            element.child(
                div()
                    .debug_selector(move || format!("mod-picture-missing-{index}"))
                    .size_full()
                    .overflow_hidden()
                    .child(named(words)),
            )
        }
    }
}
