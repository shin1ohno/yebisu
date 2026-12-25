//! A folder's rows: the enclosing folder, then its folders and files.
use super::{Page, view::note};
use crate::{
    app::Smoke,
    host_files::{
        HostPath,
        listing::{Entry, Kind, Listing},
        reader::Ask,
    },
    shell::{
        style::{color, metric, text},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb, uniform_list};

const UP: &str = "Enclosing folder";
const ICON_WIDTH: f32 = 20.;

/// What a tap on `entry` of `folder` opens; `None` for what cannot open.
fn opens(folder: &HostPath, entry: &Entry) -> Option<Ask> {
    let path = folder.child(entry.name.as_deref()?)?;
    match entry.kind {
        Kind::Folder => Some(Ask::Folder(path)),
        Kind::File => Some(Ask::File(path)),
        Kind::Other => None,
    }
}

pub(super) fn rows(page: &Page, listing: &Listing, cx: &mut Context<Smoke>) -> AnyElement {
    let folder = page.path().clone();
    let up = folder.parent();
    let first = usize::from(up.is_some());
    let entries = listing.entries.clone();
    let list = uniform_list(
        "files-rows",
        first + entries.len(),
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|index| {
                    let Some(at) = index.checked_sub(first) else {
                        let ask = up.clone().map(Ask::Folder);
                        return Some(row(index, "↑", UP, Kind::Folder, ask, cx));
                    };
                    let entry = entries.get(at)?;
                    let icon = if entry.kind == Kind::Folder {
                        "▸"
                    } else {
                        ""
                    };
                    let ask = opens(&folder, entry);
                    Some(row(index, icon, &entry.shown, entry.kind, ask, cx))
                })
                .collect::<Vec<_>>()
        }),
    )
    .track_scroll(&page.lines)
    .size_full();
    let mut about = Vec::new();
    if listing.cut {
        about.push("Only the first 2,000 names are listed".to_owned());
    }
    match listing.ignored {
        0 => {}
        1 => about.push("1 name git ignores is left out".into()),
        count => about.push(format!("{count} names git ignores are left out")),
    }
    if listing.entries.is_empty() && about.is_empty() {
        about.push("The folder is empty".into());
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .children((!about.is_empty()).then(|| note("files-about", about.join(" · "))))
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

fn row(
    index: usize,
    icon: &'static str,
    shown: &str,
    kind: Kind,
    ask: Option<Ask>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let what = match kind {
        Kind::Folder => "folder",
        Kind::File => "file",
        Kind::Other => "cannot be opened",
    };
    let selector = shown.to_owned();
    div()
        .id(("files-row", index))
        .debug_selector(move || format!("files-row-{selector}"))
        .role(Role::Button)
        .aria_label(format!("{shown}, {what}"))
        .h(px(metric::TOUCH))
        .px(px(metric::SIDE))
        .flex()
        .items_center()
        .gap(px(metric::INLINE_GAP))
        .text_points(text::NAME)
        .when(ask.is_none(), |row| row.text_color(rgb(color::DISABLED)))
        .child(
            div()
                .flex_none()
                .w(px(ICON_WIDTH))
                .text_color(rgb(color::MUTED))
                .child(icon),
        )
        .child(div().flex_1().min_w_0().truncate().child(shown.to_owned()))
        .when_some(ask, |row, ask| {
            row.on_click(cx.listener(move |this, _, _, cx| this.files_push(ask.clone(), cx)))
        })
        .into_any_element()
}
