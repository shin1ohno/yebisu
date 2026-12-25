//! One case for each kind of thing that a person copies, with the types that
//! its app writes, and what a paste makes of it. Each Herdr has a test that
//! takes them all (`core/paste_table_tests.rs` and
//! `terminal_input_tests/hardware/paste_table.rs`). The types of Photos, the
//! screenshot editor and Files are what is known of them without an iPad; the
//! cases with more signs of a file stand for what they may write besides.
use super::board::Item;
use crate::clipboard_file::tests::{Folder, MARK, heic, picture_of};
use image::ImageFormat::{Jpeg, Png, Tiff};

const ADDRESS: &str = "public.file-url";
const TEXT: &str = super::TEXT;
const PHOTOS: &str = "com.apple.mobileslideshow.asset.localidentifier";
const NOTHING: &str = "No supported clipboard representation";

/// What the host gets, and what is pasted.
pub(crate) enum Expected {
    /// Nothing is sent. This text is pasted.
    Text(&'static str),
    /// One PNG with these sides, by the way of a copied picture. Herdr 2 gets
    /// `paste.png` and its path is pasted; Herdr 1 pastes it itself.
    Picture(u32, u32),
    /// These bytes, under the first name on Herdr 2 and the second on Herdr 1.
    /// Their paths are pasted once.
    Files(Vec<(&'static str, &'static str, Vec<u8>)>),
    /// Nothing is sent and nothing pasted. The notice says this.
    Refused(&'static str),
}

pub(crate) struct Case {
    pub what: &'static str,
    pub items: Vec<Item>,
    pub expected: Expected,
}

/// Stands for the iPad's decoder: every HEIC picture of the cases is this one.
pub(crate) fn decoded_heic(_: &[u8]) -> Result<Vec<u8>, crate::handoff::pictures::Refused> {
    Ok(picture_of(Jpeg, 8, 9))
}

pub(crate) fn cases(folder: &Folder) -> Vec<Case> {
    use Expected::{Files, Picture, Refused, Text};
    let words = |words: &str| words.as_bytes().to_vec();
    let bare = |types: &[&'static str]| types.iter().map(|kind| (*kind, Vec::new())).collect();
    // The forms on the clipboard have other sides than a file, so that the
    // case tells which was taken.
    let (png, jpeg) = (picture_of(Png, 24, 32), picture_of(Jpeg, 20, 30));
    let original = folder.file("IMG_0001.HEIC", &heic(400, 300));
    let shot = folder.file("shot 1.png", &picture_of(Png, 40, 10));
    let note = folder.file("メモ 1.txt", b"note");
    let pdf = folder.file("report 1.pdf", b"%PDF-1.7");
    let table = folder.file("table.csv", b"a,b");
    let snap = folder.file("snap.jpg", &picture_of(Jpeg, 30, 20));
    let rich = folder.file("letter.rtf", b"{\\rtf1 bold}");
    let contact = folder.file("Kate Bell.vcf", b"BEGIN:VCARD");
    let event = folder.file("Lunch.ics", b"BEGIN:VCALENDAR");
    let secret = folder.file("secret", b"hunter2");
    let odd = folder.file("notes.xyzzy", b"odd");
    let docs = folder.path("docs");
    std::fs::create_dir_all(&docs).unwrap_or_else(|e| panic!("{e}"));
    let the_pdf = || vec![("report 1.pdf", "file-1.pdf", words("%PDF-1.7"))];
    let photo = || {
        vec![
            ("public.heic", heic(400, 300)),
            ("public.jpeg", jpeg.clone()),
        ]
    };
    let with = |mut types: Vec<(&'static str, Vec<u8>)>, more: &[&'static str]| {
        types.extend(more.iter().map(|kind| (*kind, Vec::new())));
        types
    };
    let one =
        |what, types: Vec<(&'static str, Vec<u8>)>, file: Option<&std::path::PathBuf>, expected| {
            let file = file.cloned();
            let items = vec![Item {
                types,
                file,
                ..Item::default()
            }];
            Case {
                what,
                items,
                expected,
            }
        };
    let file = |types: &[&'static str], path: &std::path::PathBuf| Item {
        types: bare(types),
        file: Some(path.clone()),
        ..Item::default()
    };
    vec![
        one(
            "plain text",
            vec![(TEXT, words("hello"))],
            None,
            Text("hello"),
        ),
        one(
            "rich text",
            vec![
                ("com.apple.flat-rtfd", words("rtfd")),
                ("public.rtf", words("{\\rtf1 bold}")),
                ("public.html", words("<b>bold</b>")),
                (TEXT, words("bold")),
            ],
            None,
            Text("bold"),
        ),
        one(
            "a web address",
            vec![
                ("public.url", words("https://example.com/a")),
                (TEXT, words("https://example.com/a")),
            ],
            None,
            Text("https://example.com/a"),
        ),
        one(
            "a web address without its text",
            vec![("public.url", words("https://example.com/a"))],
            None,
            Refused(NOTHING),
        ),
        one(
            "a PNG",
            vec![("public.png", png.clone())],
            None,
            Picture(24, 32),
        ),
        one(
            "a JPEG",
            vec![("public.jpeg", jpeg.clone())],
            None,
            Picture(20, 30),
        ),
        one("a photo from Photos", photo(), None, Picture(20, 30)),
        one(
            "a photo with an address",
            with(photo(), &[ADDRESS]),
            Some(&original),
            Picture(20, 30),
        ),
        one(
            "a photo with an address and a file's type",
            with(photo(), &[PHOTOS, MARK, "public.data", ADDRESS]),
            Some(&original),
            Picture(20, 30),
        ),
        one(
            "a screenshot",
            vec![("public.png", png.clone())],
            None,
            Picture(24, 32),
        ),
        one(
            "a screenshot as UIKit writes it, with an address",
            vec![
                (ADDRESS, Vec::new()),
                ("com.apple.uikit.image", Vec::new()),
                ("public.png", png.clone()),
                ("public.jpeg", jpeg.clone()),
            ],
            Some(&shot),
            Picture(24, 32),
        ),
        one(
            "TIFF only",
            vec![("public.tiff", picture_of(Tiff, 16, 12))],
            None,
            Picture(16, 12),
        ),
        one(
            "HEIC only",
            vec![("public.heic", heic(400, 300))],
            None,
            Picture(8, 9),
        ),
        one(
            "a text file from Files",
            vec![
                (MARK, Vec::new()),
                ("public.plain-text", words("note")),
                (TEXT, words("note")),
            ],
            Some(&note),
            Files(vec![("メモ 1.txt", "file-1.txt", words("note"))]),
        ),
        one(
            "a PDF from Files",
            bare(&["com.adobe.pdf", MARK]),
            Some(&pdf),
            Files(the_pdf()),
        ),
        one(
            "a PDF with its address, name and icon",
            vec![
                (ADDRESS, Vec::new()),
                (TEXT, words("report 1.pdf")),
                ("public.png", png.clone()),
            ],
            Some(&pdf),
            Files(the_pdf()),
        ),
        one(
            "a PDF from Mail",
            bare(&["com.adobe.pdf"]),
            Some(&pdf),
            Files(the_pdf()),
        ),
        one(
            "a picture file from Files",
            vec![(MARK, Vec::new()), ("public.png", png)],
            Some(&shot),
            Picture(40, 10),
        ),
        Case {
            what: "several files",
            items: vec![
                file(&[MARK, "com.adobe.pdf"], &pdf),
                file(&[MARK, "public.comma-separated-values-text"], &table),
                file(&[MARK, "public.png"], &shot),
            ],
            expected: Files(vec![
                ("report 1.pdf", "file-1.pdf", words("%PDF-1.7")),
                ("table.csv", "file-2.csv", words("a,b")),
                ("shot 1.png", "file-3.png", picture_of(Png, 40, 10)),
            ]),
        },
        Case {
            what: "a photo and a PDF",
            items: vec![
                file(&["public.jpeg", ADDRESS], &snap),
                file(&["com.adobe.pdf", ADDRESS], &pdf),
            ],
            expected: Files(vec![
                ("snap.jpg", "file-1.jpg", picture_of(Jpeg, 30, 20)),
                ("report 1.pdf", "file-2.pdf", words("%PDF-1.7")),
            ]),
        },
        Case {
            what: "two photos and a text file",
            items: vec![
                file(&["public.jpeg", ADDRESS], &snap),
                file(&["public.png", ADDRESS], &shot),
                file(&[MARK, "public.plain-text"], &note),
            ],
            expected: Files(vec![
                ("snap.jpg", "file-1.jpg", picture_of(Jpeg, 30, 20)),
                ("shot 1.png", "file-2.png", picture_of(Png, 40, 10)),
                ("メモ 1.txt", "file-3.txt", words("note")),
            ]),
        },
        one(
            "a rich text file from Files",
            vec![
                (MARK, Vec::new()),
                ("public.rtf", words("{\\rtf1 bold}")),
                (TEXT, words("bold")),
            ],
            Some(&rich),
            Files(vec![("letter.rtf", "file-1.rtf", words("{\\rtf1 bold}"))]),
        ),
        one(
            "a picture from Safari with its address",
            vec![
                ("public.jpeg", jpeg.clone()),
                ("public.url", words("https://example.com/a.jpg")),
                (TEXT, words("https://example.com/a.jpg")),
            ],
            None,
            Picture(20, 30),
        ),
        one(
            "a contact",
            bare(&["public.vcard"]),
            Some(&contact),
            Files(vec![("Kate Bell.vcf", "file-1.vcf", words("BEGIN:VCARD"))]),
        ),
        one(
            "a contact with its text",
            vec![
                ("public.vcard", words("BEGIN:VCARD")),
                (TEXT, words("Kate Bell")),
            ],
            Some(&contact),
            Text("Kate Bell"),
        ),
        one(
            "a calendar entry",
            bare(&["com.apple.ical.ics"]),
            Some(&event),
            Files(vec![("Lunch.ics", "file-1.ics", words("BEGIN:VCALENDAR"))]),
        ),
        one(
            "a place from Maps",
            vec![
                ("com.apple.mapkit.map-item", words("place")),
                ("public.vcard", words("BEGIN:VCARD")),
                ("public.url", words("https://maps.apple.com/?q=a")),
                (TEXT, words("https://maps.apple.com/?q=a")),
            ],
            None,
            Text("https://maps.apple.com/?q=a"),
        ),
        one(
            "a password",
            vec![
                ("org.nspasteboard.ConcealedType", Vec::new()),
                (TEXT, words("hunter2")),
            ],
            None,
            Text("hunter2"),
        ),
        one(
            "a password without its text",
            bare(&["org.nspasteboard.ConcealedType", "com.example.password"]),
            Some(&secret),
            Refused(NOTHING),
        ),
        one(
            "a PDF with the mark of a clipboard manager",
            bare(&["org.nspasteboard.source", "com.adobe.pdf"]),
            Some(&pdf),
            Files(the_pdf()),
        ),
        one(
            "a file of an unknown type",
            bare(&[MARK, "dyn.ah62d4rv4ge81u5pe"]),
            Some(&odd),
            Refused("Paste refused: iPadOS does not offer the contents of notes.xyzzy"),
        ),
        one(
            "a file of an unknown type with its address",
            bare(&[ADDRESS, "dyn.ah62d4rv4ge81u5pe"]),
            Some(&odd),
            Files(vec![("notes.xyzzy", "file-1.xyzzy", words("odd"))]),
        ),
        one(
            "a folder",
            bare(&["public.folder", MARK]),
            Some(&docs),
            Refused("Paste refused: docs is a folder"),
        ),
        Case {
            what: "an empty clipboard",
            items: Vec::new(),
            expected: Refused(NOTHING),
        },
    ]
}
