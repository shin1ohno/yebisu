//! Which clipboard items are files, what they are called, and which files a
//! paste reads.
use super::*;
use crate::{
    core_file_paste::{CORE_LIMITS as CORE, SSH_LIMITS as SSH},
    core_paste_view::paste_error,
    handoff::CORE_IMAGE_LIMIT,
    handoff::pictures::FILE_LIMIT,
    handoff_clipboard::board,
};
use std::{
    cell::Cell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// How the Files app marks an item.
pub(crate) const MARK: &str = "com.apple.DocumentManager.uti.FPItem.File";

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

/// `name` as a host gets it.
pub(crate) fn cleaned(name: &str) -> String {
    clean_name(name)
}

pub(crate) fn picture(format: image::ImageFormat) -> Vec<u8> {
    picture_of(format, 24, 32)
}

pub(crate) fn picture_of(format: image::ImageFormat, width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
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

/// A clipboard with one file that does not come, for `why`: whether its
/// worker knew by then that nobody waits any more.
pub(crate) fn missing(why: Refused) -> (board::Held, Arc<AtomicBool>) {
    let stopped = Arc::new(AtomicBool::new(false));
    let held = board::Held::new(vec![board::Item {
        types: vec![("com.adobe.pdf", Vec::new())],
        missing: Some((why, stopped.clone())),
        ..board::Item::default()
    }]);
    (held, stopped)
}

fn read(paths: &[PathBuf], limits: Limits, pending: Pending<'_>) -> Result<Content> {
    let sources = paths.iter().cloned().map(Source::Path).collect();
    Files(Ok(sources)).read(limits, pending)
}

fn ready(paths: &[PathBuf]) -> Vec<(String, Vec<u8>)> {
    match read(paths, CORE, &|| true) {
        Ok(Content::Files(files)) => files.into_iter().map(|f| (f.name, f.bytes)).collect(),
        Ok(Content::Picture(_)) => panic!("a picture"),
        Err(error) => panic!("{error}"),
    }
}

#[track_caller]
fn refuses(result: Result<Content>, reason: &str) {
    match result {
        Ok(_) => panic!("accepted, not {reason:?}"),
        Err(error) => assert_eq!(paste_error(error), reason),
    }
}

#[track_caller]
fn refused(paths: &[PathBuf], reason: &str) {
    refuses(
        read(paths, CORE, &|| true),
        &format!("Paste refused: {reason}"),
    );
}

fn items(items: &[&[&str]]) -> Vec<Vec<String>> {
    items
        .iter()
        .map(|types| types.iter().map(|name| (*name).to_owned()).collect())
        .collect()
}

#[test]
fn a_file_name_from_another_app_is_cleaned() {
    for (name, clean) in [
        ("notes.txt", "notes.txt"),
        ("report 1.pdf", "report 1.pdf"),
        ("請求書.pdf", "請求書.pdf"),
        ("../../.ssh/authorized_keys", "authorized_keys"),
        ("a\\b\\c.txt", "c.txt"),
        ("evil\u{202e}fdp.sh\n", "evilfdp.sh"),
        ("a\u{2028}b\u{61c}.txt", "ab.txt"),
        (".bashrc", ".bashrc"),
        ("..", UNNAMED),
        ("dir/", UNNAMED),
        ("\u{200b}", UNNAMED),
        ("", UNNAMED),
        // Blank letters and signs hide a part of a name as well.
        ("a\u{e0041}\u{fff9}b\u{3164}.txt", "ab.txt"),
        ("a\u{ad}b\u{2800}\u{34f}.txt", "ab.txt"),
        ("a\u{115f}\u{1160}\u{180e}\u{ffa0}\u{feff}\u{2066}b", "ab"),
        ("\u{3164}\u{e0020}", UNNAMED),
        // No host path is a Windows one, so its device names are no danger.
        ("con.txt", "con.txt"),
    ] {
        assert_eq!(clean_name(name), clean, "{name:?}");
    }
    let long = clean_name(&format!("{}.pdf", "長".repeat(300)));
    assert!(
        long.len() <= NAME_LIMIT && long.ends_with("長.pdf"),
        "{long}"
    );
    let odd = clean_name(&format!("a.{}", "x".repeat(300)));
    assert_eq!(odd.len(), NAME_LIMIT);
}

#[test]
fn a_file_is_told_from_a_link_by_its_types_alone() {
    let kind = |types: &[&str]| {
        let found = file_items(&items(&[types]));
        found.first().map(|(index, kind)| {
            assert_eq!(*index, 0);
            kind.clone()
        })
    };
    let data = |kind: &str| Kind::Data(kind.to_owned());
    let address = Some(Kind::Address { place: 0, of: 1 });
    assert_eq!(kind(&["com.adobe.pdf", FILE_URL]), address);
    assert_eq!(
        kind(&[FILE_URL, "com.apple.x", "public.plain-text"]),
        address
    );
    assert_eq!(
        kind(&[MARK, "com.apple.x", "public.plain-text"]),
        Some(data("public.plain-text"))
    );
    // Apple's own types are contents too when there is no other.
    let movie = "com.apple.quicktime-movie";
    assert_eq!(kind(&[MARK, movie]), Some(data(movie)));
    assert_eq!(kind(&["public.url", "public.url-name"]), None);
    assert_eq!(kind(&["com.apple.uikit.color", "dyn.ah62d4"]), None);
    assert_eq!(file_items(&[]), []);
    // Several files keep their places and their order.
    let pdf = &["com.adobe.pdf"][..];
    let zip = &["public.zip-archive"][..];
    assert_eq!(
        file_items(&items(&[pdf, zip])),
        [(0, data("com.adobe.pdf")), (1, data("public.zip-archive"))]
    );
    // A web address is pasted as before, and so are text and pictures.
    assert_eq!(file_items(&items(&[pdf, &["public.url"], zip])), []);
    assert_eq!(
        kind(&["com.apple.flat-rtfd", "public.utf8-plain-text"]),
        None
    );
    assert_eq!(kind(&["com.example.canvas", "public.png"]), None);
}

/// A clipboard manager says things about an item that are no contents of it.
#[test]
fn the_marks_of_a_clipboard_manager_are_no_file() {
    let source = "org.nspasteboard.source";
    let concealed = "org.nspasteboard.ConcealedType";
    let pdf = Kind::Data("com.adobe.pdf".to_owned());
    for types in [
        &[source, "com.adobe.pdf"][..],
        &["org.nspasteboard.AutoGeneratedType", MARK, "com.adobe.pdf"],
    ] {
        assert_eq!(file_items(&items(&[types])), [(0, pdf.clone())]);
    }
    assert_eq!(file_items(&items(&[&[source]])), []);
    // A password is never written to a file, with its text or without it.
    for types in [
        &[concealed][..],
        &[concealed, "com.agilebits.onepassword"],
        &["com.agilebits.onepassword", concealed],
        &["public.utf8-plain-text", concealed],
    ] {
        assert_eq!(file_items(&items(&[types])), [], "{types:?}");
    }
}

/// What Photos and the screenshot editor write besides the picture is known
/// from an iPad only, so every sign of a file is tried with it.
#[test]
fn a_photo_or_a_screenshot_with_signs_of_a_file_stays_a_picture() {
    let photo = "com.apple.mobileslideshow.asset.localidentifier";
    for types in [
        &["public.heic", "public.jpeg"][..],
        &["public.heic", "public.jpeg", FILE_URL],
        &[FILE_URL, "public.jpeg"],
        &[FILE_URL, "public.data", "public.image", "public.png"],
        &[FILE_URL, "dyn.ah62d4", "public.png"],
        // A Live Photo has its film too.
        &[
            "com.apple.live-photo-bundle",
            "public.heic",
            "public.jpeg",
            "com.apple.quicktime-movie",
            FILE_URL,
        ],
        // Signed, even with the Files app's mark or another form first.
        &[photo, MARK, "public.jpeg", FILE_URL],
        &["public.mpeg-4", photo, "public.jpeg", FILE_URL],
        &["com.apple.uikit.image", MARK, "public.png"],
    ] {
        assert_eq!(file_items(&items(&[types])), [], "{types:?}");
        // Several photos are what they were, too.
        assert_eq!(file_items(&items(&[types, types])), [], "{types:?}");
    }
    // These have a picture, and are files.
    for types in [
        &[MARK, "public.png"][..],
        &["com.adobe.pdf", "public.png", FILE_URL],
        &[FILE_URL, "public.utf8-plain-text", "public.tiff"],
        // A film from Photos, which has no picture.
        &[photo, "com.apple.quicktime-movie", FILE_URL],
    ] {
        assert_eq!(file_items(&items(&[types])).len(), 1, "{types:?}");
    }
    // A picture among files is not left out.
    let photo = &["public.jpeg", FILE_URL][..];
    let found = file_items(&items(&[photo, &["com.adobe.pdf", FILE_URL]]));
    assert_eq!(found.len(), 2);
}

#[test]
fn the_name_comes_from_the_item_or_the_type() {
    let name = |own: Option<&str>, path: &str| full_name(own, Path::new(path));
    assert_eq!(name(Some("report 1.pdf"), "/t/file.pdf"), "report 1.pdf");
    // The system's copy has the extension that the name lacks.
    assert_eq!(name(Some("請求書"), "/t/file.pdf"), "請求書.pdf");
    assert_eq!(name(Some("v1.2 notes"), "/t/file.txt"), "v1.2 notes.txt");
    assert_eq!(name(Some("photo.JPG"), "/t/file.jpeg"), "photo.JPG");
    // What follows the last point of a version or a date is no extension.
    assert_eq!(name(Some("report v1.2"), "/t/file.pdf"), "report v1.2.pdf");
    assert_eq!(name(Some("2026.12.25"), "/t/file.csv"), "2026.12.25.csv");
    assert_eq!(name(Some("backup.001"), "/t/file.001"), "backup.001");
    assert_eq!(name(Some("song.mp3"), "/t/file.mpga"), "song.mp3");
    assert_eq!(name(Some("v1.2"), "/t/file"), "v1.2");
    assert_eq!(name(Some("Makefile"), "/t/Makefile"), "Makefile");
    assert_eq!(name(Some("../b"), "/t/file"), "b");
    assert_eq!(name(None, "/t/file.pdf"), "pasted-file.pdf");
    assert_eq!(name(None, "/t/file"), "pasted-file");
    assert_eq!(name(None, "/t/file.$(id)"), "pasted-file");
    let long = name(Some(&"長".repeat(300)), "/t/file.pdf");
    assert!(long.len() <= NAME_LIMIT && long.ends_with("長.pdf"));
}

/// herdr-app#629: a file whose type iPadOS does not know cannot be read. It is
/// named in the refusal, never left out while the others are pasted.
#[test]
fn issue_629_a_file_of_an_unknown_type_is_refused_and_not_left_out() {
    let pdf = &["com.adobe.pdf"][..];
    let known = Kind::Data("com.adobe.pdf".to_owned());
    for odd in [&["dyn.ah62d4"][..], &[MARK, "dyn.ah62d4"], &[MARK]] {
        let first = if odd.contains(&MARK) {
            &[MARK, "com.adobe.pdf"][..]
        } else {
            pdf
        };
        assert_eq!(
            file_items(&items(&[first, odd])),
            [(0, known.clone()), (1, Kind::Unknown)],
            "{odd:?}"
        );
    }
    // An address is enough to read it.
    assert_eq!(
        file_items(&items(&[&[FILE_URL, "dyn.ah62d4"]])),
        [(0, Kind::Address { place: 0, of: 1 })]
    );
    // Alone, only a mark says that it is a file.
    assert_eq!(
        file_items(&items(&[&[MARK, "dyn.ah62d4"]])),
        [(0, Kind::Unknown)]
    );
    assert_eq!(file_items(&items(&[&["dyn.ah62d4"]])), []);
    // A file beside a marked one is not left out either.
    assert_eq!(
        file_items(&items(&[&[MARK, "com.adobe.pdf"], &["public.zip-archive"]])).len(),
        2
    );
    let name = |_| Some("notes\u{202e}.xyz".to_owned());
    let types = items(&[&[MARK, "com.adobe.pdf"], &[MARK, "dyn.ah62d4"]]);
    let files = choose(&types, name, |_| panic!("one was asked for"));
    refuses(
        files.map_or_else(|| panic!("no files"), |f| f.read(CORE, &|| true)),
        "Paste refused: iPadOS does not offer the contents of notes.xyz",
    );
}

#[test]
fn issue_1867_the_ipads_items_are_files_by_their_types() {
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

/// Herdr 2 gets a file under its own name, since a person and an agent want
/// `report.pdf`.
#[test]
fn a_file_goes_whole_under_its_own_clean_name() {
    let folder = Folder::new();
    for (own, sent) in [
        ("report 1.pdf", "report 1.pdf"),
        ("報告書.PDF", "報告書.PDF"),
        ("-rf.txt", "-rf.txt"),
        ("a\nb\u{1b}[31m.log", "ab[31m.log"),
        ("$(reboot);'\".csv", "$(reboot);'\".csv"),
        ("Makefile", "Makefile"),
        (".env", ".env"),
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
    for (own, sent) in [
        (&b"\xff\xfe.txt"[..], "\u{fffd}\u{fffd}.txt"),
        (b"a.\xff", "a.\u{fffd}"),
    ] {
        let path = folder.file(std::ffi::OsStr::from_bytes(own), b"abc");
        assert_eq!(ready(&[path])[0].0, sent);
    }
}

#[test]
fn several_files_keep_their_order_and_tiff_among_them_becomes_png() {
    use image::ImageFormat::{Jpeg, Png, Tiff};
    let folder = Folder::new();
    let sent = ready(&[
        folder.file("b.txt", b"b"),
        folder.file("photo.tiff", &picture(Tiff)),
        folder.file("a.txt", b"a"),
        // A camera's raw file is TIFF inside and is no picture to convert.
        folder.file("raw.dng", b"II*\0\x08\0\0\0raw"),
        folder.file("exact.jpg", &picture(Jpeg)),
    ]);
    let names: Vec<_> = sent.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["b.txt", "photo.png", "a.txt", "raw.dng", "exact.jpg"]
    );
    assert_eq!(sent[0].1, b"b");
    assert_eq!(sent[2].1, b"a");
    assert_eq!(sent[3].1, b"II*\0\x08\0\0\0raw");
    assert_eq!(sent[4].1, picture(Jpeg));
    let png =
        image::load_from_memory_with_format(&sent[1].1, Png).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((png.width(), png.height()), (24, 32));
}

#[test]
fn one_copied_picture_is_the_picture_paste_it_always_was() {
    use image::ImageFormat::{Gif, Jpeg, Png, Tiff, WebP};
    let folder = Folder::new();
    for format in [Png, Jpeg, Gif, WebP, Tiff] {
        // By what it holds, not by its name.
        let path = folder.file("picture", &picture(format));
        let Ok(Content::Picture(png)) = read(&[path], CORE, &|| true) else {
            panic!("{format:?}");
        };
        assert_eq!(
            image::guess_format(&png).ok(),
            Some(Png),
            "{format:?} is sent as PNG"
        );
    }
    let broken = folder.file("shot 1.png", b"\x89PNG\r\n\x1a\n");
    refused(&[broken], "shot 1.png: invalid image");
}

#[cfg(unix)]
#[test]
fn a_folder_a_link_a_pipe_and_a_device_are_refused() {
    let folder = Folder::new();
    let file = folder.file("real.txt", b"secret");
    let link = folder.path("link.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap_or_else(|e| panic!("{e}"));
    refused(&[link], "link.txt is a link to another file");
    let package = folder.path("Report.pages");
    fs::create_dir(&package).unwrap_or_else(|e| panic!("{e}"));
    refused(&[package], "Report.pages is a folder");
    let pipe = folder.path("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.is_ok_and(|status| status.success()));
    refused(&[pipe], "pipe is not a regular file");
    refused(&["/dev/zero".into()], "zero is not a regular file");
}

#[test]
fn a_file_that_is_not_here_says_why() {
    let folder = Folder::new();
    refused(
        &[folder.path("gone.pdf")],
        "gone.pdf is not downloaded, or is no file",
    );
    folder.file(".later.pdf.icloud", b"bplist00");
    refused(
        &[folder.path("later.pdf")],
        "later.pdf is still in iCloud; open it in Files first",
    );
    refused(&[folder.file("empty.txt", b"")], "empty.txt is empty");
    // Another error than that there is no file.
    refused(
        &[folder.file("no-folder", b"x").join("a.txt")],
        "a.txt cannot be read",
    );
    // One bad file refuses the others with it, and says which it is.
    let good = folder.file("good.txt", b"good");
    refused(
        &[good, folder.path("gone.pdf")],
        "gone.pdf is not downloaded, or is no file",
    );
}

/// `size` bytes that take no room on the disk, after `head`.
fn sparse(folder: &Folder, name: &str, head: &[u8], size: u64) -> PathBuf {
    let path = folder.file(name, head);
    let file = fs::File::options().write(true).open(&path);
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
    refused(&[huge], "huge.bin is too large; 2 MiB at most");
    refused(
        &[sparse(&folder, "over.bin", b"", limit + 1)],
        "over.bin is too large; 2 MiB at most",
    );
    let exact = sparse(&folder, "exact.bin", b"", limit);
    assert_eq!(ready(&[exact])[0].1.len(), CORE_IMAGE_LIMIT);
    let head = b"\x89PNG\r\n\x1a\n";
    let picture = sparse(&folder, "huge.png", head, IMAGE_LIMIT as u64 + 1);
    refused(&[picture], "huge.png is too large; 128 MiB at most");
    let over = sparse(&folder, "over1.bin", b"", FILE_LIMIT as u64 + 1);
    refuses(
        read(&[over], SSH, &|| true),
        "Paste refused: over1.bin is too large; 5 MiB at most",
    );
    let exact = sparse(&folder, "exact1.bin", b"", FILE_LIMIT as u64);
    assert!(read(&[exact], SSH, &|| true).is_ok());
}

/// Loading a file copies or downloads it, which a refused paste must not do.
#[test]
fn a_folder_or_an_eleventh_file_refuses_all_before_one_is_loaded() {
    let choice = |types: &[Vec<String>], loads: bool| {
        let asked = Cell::new(0);
        let name = |index| Some(format!("{index}.x"));
        let files = choose(types, name, |items| {
            asked.set(items.len());
            Vec::new()
        });
        assert_eq!(asked.get(), if loads { types.len() } else { 0 });
        files.unwrap_or_else(|| panic!("no files"))
    };
    let pdf = &[MARK, "com.adobe.pdf"][..];
    choice(&items(&[pdf; 10]), true);
    refuses(
        choice(&items(&[pdf; 11]), false).read(CORE, &|| true),
        "Paste refused: 11 files; 10 at most",
    );
    refuses(
        choice(&items(&[pdf, &["public.folder", MARK]]), false).read(CORE, &|| true),
        "Paste refused: 1.x is a folder",
    );
    let folder = Folder::new();
    let paths: Vec<_> = (0..10)
        .map(|n| folder.file(format!("{n}.txt"), b"x"))
        .collect();
    assert_eq!(ready(&paths).len(), 10);
}

/// The clipboard was another one when the files were asked for, or the one
/// that is still in iCloud did not come in time.
#[test]
fn a_file_that_does_not_come_says_why() {
    for (why, text) in [
        (Refused::Replaced, "Paste refused: the clipboard changed"),
        (
            Refused::Cloud,
            "Paste refused: late.pdf is still in iCloud; open it in Files first",
        ),
        (Refused::Stopped, CANCELLED),
    ] {
        let files = Files(Ok(vec![Source::Missing(why, Arc::default())]));
        refuses(files.read(CORE, &|| true), text);
    }
}

#[test]
fn a_cancelled_paste_stops_in_the_middle_of_a_file() {
    let folder = Folder::new();
    let path = sparse(&folder, "a.bin", b"", CORE_IMAGE_LIMIT as u64);
    let asked = Cell::new(0);
    let pending = || {
        asked.set(asked.get() + 1);
        asked.get() < 3
    };
    refuses(read(&[path], CORE, &pending), CANCELLED);
    assert_eq!(asked.get(), 3);
}

/// The files after the first are not there: a look at one would say so.
#[test]
fn a_cancelled_paste_reads_no_file_after_the_one_it_is_at() {
    let folder = Folder::new();
    let paths = [
        folder.file("a.txt", b"a"),
        folder.path("b.txt"),
        folder.path("c.txt"),
    ];
    // Two looks at the paste are for the first file, the third for the next.
    for allowed in 0..3 {
        let asked = Cell::new(0);
        let pending = || {
            asked.set(asked.get() + 1);
            asked.get() <= allowed
        };
        refuses(read(&paths, CORE, &pending), CANCELLED);
        assert_eq!(asked.get(), allowed + 1);
    }
    refused(&paths, "b.txt is not downloaded, or is no file");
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
        true
    };
    refuses(
        read(std::slice::from_ref(&path), CORE, &grow),
        "Paste refused: log.txt changed while it was read",
    );
}

#[test]
fn a_file_that_shrinks_while_it_is_read_is_refused() {
    let folder = Folder::new();
    let path = folder.file("log.txt", &vec![b'x'; CHUNK]);
    let asked = Cell::new(0);
    let shrink = || {
        asked.set(asked.get() + 1);
        if asked.get() == 2 {
            let file = fs::File::options().write(true).open(&path);
            file.and_then(|file| file.set_len(100))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        true
    };
    refuses(
        read(std::slice::from_ref(&path), CORE, &shrink),
        "Paste refused: log.txt changed while it was read",
    );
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
    assert!(out.get_ref().len() > FILE_LIMIT);
    let folder = Folder::new();
    let picture = folder.file("noise.png", out.get_ref());
    let width = |png: &[u8]| {
        image::load_from_memory(png)
            .unwrap_or_else(|e| panic!("{e}"))
            .width()
    };
    match read(std::slice::from_ref(&picture), SSH, &|| true) {
        Ok(Content::Picture(png)) => assert_eq!(width(&png), 1500),
        _ => panic!("no picture"),
    }
    match read(&[picture, folder.file("a.txt", b"a")], SSH, &|| true) {
        Ok(Content::Files(files)) => {
            assert!(files[0].bytes.len() <= FILE_LIMIT);
            assert_eq!(width(&files[0].bytes), 750);
        }
        _ => panic!("no files"),
    }
}

/// The notice keeps the end of a long text only, so a long name is cut in the
/// middle: what is wrong, the start and the extension all stay.
#[test]
fn a_long_name_leaves_room_for_the_reason() {
    use crate::host_text::excerpt;
    assert_eq!(short("abcdefgh", 8), "abcdefgh");
    assert_eq!(short("長bcdefgh報", 8), "長bc…fgh報");
    let folder = Folder::new();
    let long = format!("start {} end.pdf", "n".repeat(100));
    let result = read(&[folder.path(&long)], CORE, &|| true);
    let Err(error) = result else {
        panic!("accepted");
    };
    let text = excerpt(paste_error(error).as_bytes());
    assert!(
        text.starts_with("Paste refused: start nnn") && text.contains("nn end.pdf is not "),
        "{text}"
    );
    let name = |_| Some("長".repeat(39) + ".xyzzy");
    let types = items(&[&[MARK, "dyn.ah62d4"]]);
    let files = choose(&types, name, |_| panic!("asked for"));
    let Some(Err(error)) = files.map(|files| files.read(CORE, &|| true)) else {
        panic!("accepted");
    };
    let text = excerpt(paste_error(error).as_bytes());
    assert!(text.starts_with("Paste refused: iPadOS ") && text.ends_with("長.xyzzy"));
}
