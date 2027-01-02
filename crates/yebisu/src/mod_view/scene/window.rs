//! Windows a mod opened over the terminal. The pinned wire's `Overlay` has an
//! ID and nothing else, so the content is a view of its own in the same
//! publication, whose root says which overlay it belongs to with
//! `overlay_window(id, title, resizable)` and where with its own `left`,
//! `top`, `w` and `h`.
use super::{Scene, Source};
use crate::mod_view::{Result, notice, tables};
use std::sync::Arc;
use yebisu_mod_wire as wire;

/// The windows of one mod.
const WINDOWS: usize = 8;
/// A window without a size of its own, in points.
const WIDTH: f32 = 360.;
const HEIGHT: f32 = 280.;
/// The characters of a title.
const TITLE: usize = 80;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModWindow {
    /// The overlay's ID: where the person put the window is kept under it.
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) resizable: bool,
    /// Where the mod asks for it; the middle of the window without a place.
    pub(crate) place: Option<(f32, f32)>,
    pub(crate) size: (f32, f32),
    pub(crate) view: Arc<Scene>,
}

pub(super) fn windows(source: &Source, publish: &wire::Publish) -> Result<Vec<ModWindow>> {
    let open = |id: &str| {
        let overlay = |overlay: &&wire::Overlay| overlay.kind == wire::OverlayKind::Overlay;
        let mut overlays = publish.overlays_full.iter().filter(overlay);
        overlays.any(|overlay| overlay.id == id)
    };
    let mut windows: Vec<ModWindow> = Vec::new();
    for view in publish.views_full.iter().skip(1) {
        let Some((id, title, resizable)) = view.nodes.get(view.root).and_then(named) else {
            continue;
        };
        let twice = windows.iter().any(|window| window.id == id);
        if !open(id) || twice || windows.len() == WINDOWS {
            continue;
        }
        let mut scene = Scene::of_view(source.clone(), publish, view)?;
        let mut style = super::Style::default();
        if let Some(root) = scene.nodes.get_mut(scene.root) {
            style = root.style;
            // The frame has the size and the place; the view fills it.
            (root.style.width, root.style.height) = (None, None);
            (root.style.left, root.style.top) = (None, None);
            root.style.absolute = false;
            root.style.fill = true;
        }
        windows.push(ModWindow {
            id: id.into(),
            title: plain_title(title),
            resizable,
            place: style.left.zip(style.top),
            size: (style.width.unwrap_or(WIDTH), style.height.unwrap_or(HEIGHT)),
            view: Arc::new(scene),
        });
    }
    Ok(windows)
}

/// The mod's words for the app's title bar, on one line.
fn plain_title(title: &str) -> String {
    let words = title.split_whitespace().take(TITLE);
    let line = words.collect::<Vec<_>>().join(" ");
    notice::plain(&line, TITLE).trim().to_owned()
}

fn named(root: &wire::Node) -> Option<(&str, &str, bool)> {
    root.ops.iter().find_map(|op| match op {
        wire::Op::Method { name, args } if name == tables::OVERLAY_WINDOW => {
            match args.as_slice() {
                [
                    wire::Argument::Text(id),
                    wire::Argument::Text(title),
                    wire::Argument::Bool(resizable),
                ] => Some((id.as_str(), title.as_str(), *resizable)),
                _ => None,
            }
        }
        _ => None,
    })
}
