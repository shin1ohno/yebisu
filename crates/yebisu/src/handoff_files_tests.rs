//! Which clipboard items are files, and which files a paste reads.
use super::*;
use crate::core_paste_view::paste_error;
use crate::handoff::{CORE_IMAGE_LIMIT, Payload, prepare, prepare_until};
use std::{cell::Cell, path::PathBuf, sync::atomic::AtomicUsize};

/// A folder of its own for one test.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("yebisu-files-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("folder: {e}"));
        Self(folder)
    }
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }
    pub fn file(&self, name: impl AsRef<Path>, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn picture(format: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(24, 32)
        .write_to(&mut out, format)
        .unwrap_or_else(|e| panic!("{format:?}: {e}"));
    out.into_inner()
}

/// The start of an HEIC file that says it has these sides.
pub(crate) fn heic(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\x14ispe\0\0\0\0".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(b"\0\0\0\x08mdat");
    bytes
}

/// A clipboard with a file that is still to come, for the next paste.
pub(crate) fn coming() -> Arc<AtomicBool> {
    let stopped = Arc::new(AtomicBool::new(false));
    let files = Files::new(vec![Source::Coming(stopped.clone())]);
    crate::handoff_clipboard::INJECTED
        .with(|slot| *slot.borrow_mut() = Some(Ok(Payload::Files(files))));
    stopped
}

fn files(paths: &[PathBuf]) -> Payload {
    Payload::Files(Files::new(
        paths.iter().cloned().map(Source::Path).collect(),
    ))
}

fn ready(paths: &[PathBuf]) -> Vec<(String, Vec<u8>)> {
    match prepare(files(paths), CORE_IMAGE_LIMIT) {
        Ok(Prepared::Files(files)) => files
            .into_iter()
            .map(|(name, bytes)| (name, bytes.to_vec()))
            .collect(),
        Ok(_) => panic!("not files"),
        Err(error) => panic!("{error}"),
    }
}

#[track_caller]
fn refused(paths: &[PathBuf], reason: &str) {
    match prepare(files(paths), CORE_IMAGE_LIMIT) {
        Ok(_) => panic!("{paths:?} was accepted"),
        Err(error) => assert_eq!(paste_error(error), format!("Paste refused: {reason}")),
    }
}

fn items(items: &[&[&str]]) -> Vec<Vec<String>> {
    items
        .iter()
        .map(|types| types.iter().map(|name| (*name).to_owned()).collect())
        .collect()
}

#[test]
fn issue_1867_the_ipads_items_are_files_by_their_types() {
    const MARK: &str = "com.apple.DocumentManager.uti.FPItem.File";
    let data = |name: &str| Kind::Data(name.to_owned());
    let check = |types: &[&[&str]], expected: &[(usize, Kind)]| {
        assert_eq!(file_items(&items(types)), expected, "{types:?}");
    };
    // From the Files app: also a picture and a text file, and several.
    check(&[&["com.adobe.pdf", MARK]], &[(0, data("com.adobe.pdf"))]);
    check(
        &[&[MARK, "public.png"], &["public.plain-text", MARK]],
        &[(0, data("public.png")), (1, data("public.plain-text"))],
    );
    // An address comes with the file's name as text and its icon.
    check(
        &[&["public.file-url", "public.utf8-plain-text", "public.tiff"]],
        &[(0, Kind::Address { place: 0, of: 1 })],
    );
    for folder in ["public.folder", "public.directory", "public.volume"] {
        check(&[&[folder, MARK]], &[(0, Kind::Folder)]);
    }
    check(
        &[&["public.file-url", "public.folder"]],
        &[(0, Kind::Folder)],
    );
    // iPadOS lists the addresses without the numbers of their items. One of a
    // web page, or an item without one, must not shift the file's own.
    let file = |place, of| Kind::Address { place, of };
    check(
        &[
            &["public.url"],
            &["public.png", MARK],
            &["public.file-url", "public.url"],
            &["public.file-url"],
        ],
        &[(1, data("public.png")), (2, file(1, 3)), (3, file(2, 3))],
    );
    // A PDF from another app has no mark.
    check(&[&["com.adobe.pdf"]], &[(0, data("com.adobe.pdf"))]);
}

#[test]
fn text_pictures_and_web_addresses_are_no_files() {
    for types in [
        &["public.utf8-plain-text"][..],
        &["public.plain-text"],
        &["public.utf16-plain-text"],
        &["public.png"],
        &["public.heic"],
        &["public.tiff", "com.apple.uikit.image"],
        &["public.url", "public.utf8-plain-text"],
        &["public.url"],
        &["public.html", "public.rtf"],
        &["com.adobe.pdf", "public.png"],
        &["com.apple.uikit.color"],
        &["com.apple.flat-rtfd"],
        &["com.apple.rtfd"],
        &["com.apple.webarchive"],
        &[],
    ] {
        assert_eq!(file_items(&items(&[types])), [], "{types:?}");
    }
    assert_eq!(file_items(&[]), []);
}

#[test]
fn a_file_goes_whole_under_a_name_that_yebisu_makes() {
    let folder = Folder::new();
    let long = format!("{}.pdf", "n".repeat(240));
    for (own, sent) in [
        ("report 1.pdf", "file-1.pdf"),
        ("報告書.PDF", "file-1.pdf"),
        ("-rf.txt", "file-1.txt"),
        ("a\nb\u{1b}[31m.log", "file-1.log"),
        ("$(reboot);'\".csv", "file-1.csv"),
        ("x.p f", "file-1"),
        ("x.$(id)", "file-1"),
        ("x.報告", "file-1"),
        ("x.abcdefghij", "file-1.abcdefghij"),
        ("x.abcdefghijk", "file-1"),
        ("Makefile", "file-1"),
        (".env", "file-1"),
        (long.as_str(), "file-1.pdf"),
    ] {
        let path = folder.file(own, b"%PDF-1.7\n%%x");
        assert_eq!(
            ready(&[path]),
            [(sent.to_owned(), b"%PDF-1.7\n%%x".to_vec())],
            "{own:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_no_utf_8_does_not_stop_the_file() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = Folder::new();
    for (own, sent) in [(&b"\xff\xfe.txt"[..], "file-1.txt"), (b"a.\xff", "file-1")] {
        let path = folder.file(std::ffi::OsStr::from_bytes(own), b"abc");
        assert_eq!(ready(&[path])[0].0, sent);
    }
}

#[test]
fn several_files_keep_their_order_and_pictures_among_them_become_png() {
    let folder = Folder::new();
    let sent = ready(&[
        folder.file("b.txt", b"b"),
        folder.file("photo.tiff", &picture(image::ImageFormat::Tiff)),
        folder.file("a.txt", b"a"),
        // A camera's raw file is TIFF inside and is no picture to convert.
        folder.file("raw.dng", b"II*\0\x08\0\0\0raw"),
    ]);
    let names: Vec<_> = sent.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["file-1.txt", "file-2.png", "file-3.txt", "file-4.dng"]
    );
    assert_eq!(sent[0].1, b"b");
    assert_eq!(sent[2].1, b"a");
    assert_eq!(sent[3].1, b"II*\0\x08\0\0\0raw");
    let png = image::load_from_memory_with_format(&sent[1].1, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((png.width(), png.height()), (24, 32));
}

#[test]
fn one_copied_picture_is_the_picture_paste_it_always_was() {
    use image::ImageFormat::{Gif, Jpeg, Png, Tiff, WebP};
    let folder = Folder::new();
    for format in [Png, Jpeg, Gif, WebP, Tiff] {
        // By what it holds, not by its name.
        let path = folder.file("picture", &picture(format));
        let Ok(Prepared::Image(png)) = prepare(files(&[path]), CORE_IMAGE_LIMIT) else {
            panic!("{format:?}");
        };
        assert_eq!(
            image::guess_format(&png).ok(),
            Some(Png),
            "{format:?} is sent as PNG"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_folder_a_link_a_pipe_and_a_device_are_refused() {
    let folder = Folder::new();
    let file = folder.file("real.txt", b"secret");
    let link = folder.path("link.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap_or_else(|e| panic!("{e}"));
    refused(&[link], "a link to another file cannot be pasted");
    let package = folder.path("Report.pages");
    fs::create_dir(&package).unwrap_or_else(|e| panic!("{e}"));
    refused(&[package], "a folder cannot be pasted");
    let pipe = folder.path("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.is_ok_and(|status| status.success()));
    refused(&[pipe], "it is not a regular file");
    refused(&["/dev/zero".into()], "it is not a regular file");
}

#[test]
fn a_file_that_is_not_here_says_why() {
    let folder = Folder::new();
    refused(
        &[folder.path("gone.pdf")],
        "the file is gone; copy it again",
    );
    folder.file(".later.pdf.icloud", b"bplist00");
    refused(
        &[folder.path("later.pdf")],
        "the file is still in iCloud; open it in Files first",
    );
    refused(&[folder.file("empty.txt", b"")], "the file is empty");
    // Another error than that there is no file.
    refused(
        &[folder.file("no-folder", b"x").join("a.txt")],
        "the file cannot be read",
    );
    // One bad file refuses the others with it, and says which it is.
    let good = folder.file("good.txt", b"good");
    refused(
        &[good, folder.path("gone.pdf")],
        "file 2: the file is gone; copy it again",
    );
}

/// `size` bytes that take no room on the disk, after `head`.
fn sparse(folder: &Folder, name: &str, head: &[u8], size: u64) -> PathBuf {
    let path = folder.file(name, head);
    let file = File::options().write(true).open(&path);
    file.and_then(|file| file.set_len(size))
        .unwrap_or_else(|e| panic!("{e}"));
    path
}

#[test]
fn a_file_over_the_limit_is_refused_by_its_size() {
    let folder = Folder::new();
    let limit = CORE_IMAGE_LIMIT as u64;
    // It could not be read into memory at all.
    let huge = sparse(&folder, "huge.bin", b"", 1 << 42);
    refused(&[huge], "the file is over 2 MiB");
    refused(
        &[sparse(&folder, "over.bin", b"", limit + 1)],
        "the file is over 2 MiB",
    );
    let exact = sparse(&folder, "exact.bin", b"", limit);
    assert_eq!(ready(&[exact])[0].1.len(), CORE_IMAGE_LIMIT);
    let head = b"\x89PNG\r\n\x1a\n";
    let picture = sparse(&folder, "huge.png", head, IMAGE_LIMIT as u64 + 1);
    refused(&[picture], "the file is over 128 MiB");
    // Herdr 1 takes a picture of 16 MiB, and a file as large as a photo.
    let over = sparse(&folder, "over1.bin", b"", pictures::FILE_LIMIT as u64 + 1);
    let most = sheprd_client::protocol::MAX_CLIPBOARD_IMAGE_PAYLOAD;
    match prepare(files(&[over]), most) {
        Err(error) => assert_eq!(paste_error(error), "Paste refused: the file is over 5 MiB"),
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn more_than_eight_files_are_refused_unread() {
    let folder = Folder::new();
    let paths: Vec<_> = (0..9)
        .map(|n| folder.file(format!("{n}.txt"), b"x"))
        .collect();
    refused(&paths, "at most 8 files at once");
    assert_eq!(ready(&paths[..8]).len(), 8);
}

#[test]
fn a_cancelled_paste_stops_in_the_middle_of_a_file() {
    let folder = Folder::new();
    let path = sparse(&folder, "a.bin", b"", CORE_IMAGE_LIMIT as u64);
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() == 3
    };
    match prepare_until(files(&[path]), CORE_IMAGE_LIMIT, &stop) {
        Err(error) => assert_eq!(paste_error(error), "Paste cancelled: target changed"),
        Ok(_) => panic!("accepted"),
    }
    assert_eq!(asked.get(), 3);
}

#[test]
fn a_file_that_grows_while_it_is_read_is_refused() {
    let folder = Folder::new();
    let path = folder.file("log.txt", &vec![b'x'; CHUNK]);
    let asked = Cell::new(0);
    let grow = || {
        asked.set(asked.get() + 1);
        if asked.get() == 2 {
            fs::write(&path, vec![b'x'; 3 * CHUNK]).unwrap_or_else(|e| panic!("{e}"));
        }
        false
    };
    match prepare_until(files(std::slice::from_ref(&path)), CORE_IMAGE_LIMIT, &grow) {
        Err(error) => assert_eq!(
            paste_error(error),
            "Paste refused: the file changed while it was read"
        ),
        Ok(_) => panic!("accepted"),
    }
}

/// Herdr 1 gives a paste its place in the line of input for a minute only.
#[test]
fn an_upload_that_is_too_late_sends_no_further_file() {
    let sent = Arc::new(AtomicUsize::new(0));
    let seen = sent.clone();
    let route = Route {
        put: Some(Arc::new(move |file: HostFile<'_>, _| {
            seen.fetch_add(1, Ordering::Relaxed);
            Ok(format!("/tmp/{}", file.name))
        })),
        host: "host".into(),
    };
    let folder = Folder::new();
    let paths = [folder.file("a", b"a"), folder.file("b", b"b")];
    let ready = prepare(files(&paths), CORE_IMAGE_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    let late = || sent.load(Ordering::Relaxed) == 1;
    match ready.on_host(&route, &AtomicBool::new(false), &late) {
        Err(error) => assert_eq!(paste_error(error), "Paste failed: the upload took too long"),
        Ok(_) => panic!("accepted"),
    }
    assert_eq!(sent.load(Ordering::Relaxed), 1);
}

/// Loading a file copies or downloads it, which a refused paste must not do.
#[test]
fn a_folder_or_a_ninth_file_refuses_all_before_one_is_loaded() {
    let file = |index| (index, Kind::Data("com.adobe.pdf".into()));
    let eight: Vec<_> = (0..8).map(file).collect();
    assert_eq!(refusal(&eight), None);
    let nine: Vec<_> = (0..9).map(file).collect();
    assert_eq!(refusal(&nine), Some((0, Refused::TooMany)));
    let refused = refusal(&[file(0), (3, Kind::Folder)]);
    assert_eq!(refused, Some((1, Refused::Folder)));
    let files = Files {
        count: 2,
        sources: Err((1, Refused::Folder)),
    };
    match prepare(Payload::Files(files), CORE_IMAGE_LIMIT) {
        Err(error) => assert_eq!(
            paste_error(error),
            "Paste refused: file 2: a folder cannot be pasted"
        ),
        Ok(_) => panic!("accepted"),
    }
}

#[cfg(unix)]
#[test]
fn a_file_swapped_after_the_check_is_not_read() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"mine");
    let secret = folder.file("secret", b"key!");
    let seen = fs::symlink_metadata(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(open(&path, &seen).is_ok());
    // The first file stays, so that its number is not used again.
    fs::rename(&path, folder.path("away")).unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(&secret, &path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(open(&path, &seen).err(), Some(Refused::Changed));
}

/// The limit of a file, 5 MiB on Herdr 1, is not that of one picture, which
/// its bridge takes up to 16 MiB. Among other files a picture is a file.
#[test]
fn a_picture_alone_stays_exact_where_one_among_files_must_fit() {
    let mut state = 1_u32;
    let noise = image::RgbImage::from_fn(1500, 1300, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [a, b, c, _] = state.to_le_bytes();
        image::Rgb([a, b, c])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    noise
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(out.get_ref().len() > pictures::FILE_LIMIT);
    let folder = Folder::new();
    let picture = folder.file("noise.png", out.get_ref());
    let most = sheprd_client::protocol::MAX_CLIPBOARD_IMAGE_PAYLOAD;
    let width = |png: &[u8]| {
        image::load_from_memory(png)
            .unwrap_or_else(|e| panic!("{e}"))
            .width()
    };
    match prepare(files(std::slice::from_ref(&picture)), most) {
        Ok(Prepared::Image(png)) => assert_eq!(width(&png), 1500),
        _ => panic!("no picture"),
    }
    match prepare(files(&[picture, folder.file("a.txt", b"a")]), most) {
        Ok(Prepared::Files(files)) => {
            assert!(files[0].1.len() <= pictures::FILE_LIMIT);
            assert_eq!(width(&files[0].1), 750);
        }
        _ => panic!("no files"),
    }
}

#[test]
fn a_file_that_shrinks_while_it_is_read_is_refused() {
    let folder = Folder::new();
    let path = folder.file("log.txt", &vec![b'x'; CHUNK]);
    let asked = Cell::new(0);
    let shrink = || {
        asked.set(asked.get() + 1);
        if asked.get() == 2 {
            let file = File::options().write(true).open(&path);
            file.and_then(|file| file.set_len(100))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        false
    };
    let files = files(std::slice::from_ref(&path));
    match prepare_until(files, CORE_IMAGE_LIMIT, &shrink) {
        Err(error) => assert_eq!(
            paste_error(error),
            "Paste refused: the file changed while it was read"
        ),
        Ok(_) => panic!("accepted"),
    }
}
