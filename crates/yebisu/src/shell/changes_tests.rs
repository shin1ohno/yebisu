//! The Changes view: what the host's answer means, how it is drawn, what it
//! remembers, and what it never does.
#[path = "changes_tests/colors.rs"]
mod colors;
#[path = "changes_tests/copy.rs"]
mod copy;
#[path = "changes_tests/copy_text.rs"]
mod copy_text;
#[path = "changes_tests/diff.rs"]
mod diff;
#[path = "changes_tests/fake.rs"]
mod fake;
#[path = "changes_tests/listing.rs"]
mod listing;
#[path = "changes_tests/script.rs"]
mod script;
#[path = "changes_tests/view.rs"]
mod view;

/// A repository in `changes.py list`'s answer: its top, its note and its
/// status entries.
type Checkout<'a> = (&'a str, &'a str, &'a [u8]);

/// What `changes.py list` prints for `folder`.
fn list_output(folder: &str, repos: &[Checkout<'_>], more: bool) -> Vec<u8> {
    let mut out = format!("yebisu-changes\0ok\0{folder}\0").into_bytes();
    for (top, note, data) in repos {
        out.extend(format!("R\0{top}\0{note}\0{}\0", data.len()).bytes());
        out.extend(*data);
    }
    out.extend(if more { &b"E\0more\0"[..] } else { b"E\0\0" });
    out
}

/// What `changes.py diff` prints.
fn diff_output(kind: &str, cut: bool, data: &[u8]) -> Vec<u8> {
    let cut = if cut { "cut" } else { "" };
    let mut out = format!("yebisu-changes\0{kind}\0{cut}\0{}\0", data.len()).into_bytes();
    out.extend(data);
    out
}
