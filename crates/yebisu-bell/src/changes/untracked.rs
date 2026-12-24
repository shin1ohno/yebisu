//! New files, which Git lists but does not compare. They are read here, and
//! only plain files are: a link could point anywhere, and opening a pipe waits.

use super::{
    MAX_FILE_LINES,
    patch::{Line, Mark, Status, content},
    shape::Shape,
};
use std::{ffi::OsStr, fs::File, io::Read as _, os::unix::ffi::OsStrExt as _, path::Path};

use yebisu_bell_core::text;

/// Read from one file at most.
const MAX_FILE: u64 = 512 * 1024;
/// Read from all files at most.
const MAX_ALL: usize = 8 * 1024 * 1024;

enum Content {
    Text(Vec<u8>),
    /// Why there are no lines to show.
    Remark(String),
}

/// Adds the files of a `ls-files -z` list below `root`.
pub(super) fn add(shape: &mut Shape, root: &Path, list: &[u8]) {
    let mut left = MAX_ALL;
    for name in list
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        // A directory is another repository inside this one.
        let found = if name.ends_with(b"/") {
            Content::Remark("別のリポジトリ".to_owned())
        } else if !shape.has_room() || left == 0 {
            Content::Remark("表示を省略しました".to_owned())
        } else {
            read(&root.join(OsStr::from_bytes(name)))
        };
        match found {
            Content::Remark(remark) => {
                shape.add(name, Status::Untracked, (0, 0), Some(remark), &[]);
            }
            Content::Text(bytes) => {
                left = left.saturating_sub(bytes.len());
                let count = bytes.split_inclusive(|byte| *byte == b'\n').count();
                let lines: Vec<Line<'_>> = bytes
                    .split_inclusive(|byte| *byte == b'\n')
                    .zip(1..)
                    .take(MAX_FILE_LINES + 1)
                    .map(|(text, number)| Line {
                        mark: Mark::Added,
                        old: None,
                        new: Some(number),
                        text: content(text),
                    })
                    .collect();
                let count = u32::try_from(count).unwrap_or(u32::MAX);
                shape.add(name, Status::Untracked, (count, 0), None, &lines);
            }
        }
    }
}

fn read(path: &Path) -> Content {
    let unreadable = || Content::Remark("読み取れませんでした".to_owned());
    let Ok(kind) = std::fs::symlink_metadata(path) else {
        return unreadable();
    };
    if kind.is_symlink() {
        let target = std::fs::read_link(path).unwrap_or_default();
        return Content::Remark(format!("リンク先: {}", clean(&target)));
    }
    if !kind.is_file() {
        return Content::Remark("通常のファイルではありません".to_owned());
    }
    if kind.len() > MAX_FILE {
        return Content::Remark("大きいファイル".to_owned());
    }
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|file| {
        // The file may have been replaced since it was looked at.
        if !file.metadata()?.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        file.take(MAX_FILE).read_to_end(&mut bytes)
    });
    match read {
        Err(_) => unreadable(),
        // The same test as Git's own.
        Ok(_) if bytes.iter().take(8_000).any(|byte| *byte == 0) => {
            Content::Remark("バイナリファイル".to_owned())
        }
        Ok(_) => Content::Text(bytes),
    }
}

fn clean(path: &Path) -> String {
    text::cut(&text::clean_line(&path.to_string_lossy()), 256).0
}
