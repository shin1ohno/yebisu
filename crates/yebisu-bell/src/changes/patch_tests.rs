#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Mark, Status, parse};

/// What Git 2.43 printed for a changed, a binary, a renamed and a quoted file.
const OUTPUT: &str = concat!(
    ":100644 100644 4cb29ea 0000000 M\0a b\0",
    ":100644 100644 d5d0b8b 0000000 M\0bin\0",
    ":100644 100644 96cc558 96cc558 R100\0old\0new\0",
    ":100644 120000 718f4d2 0000000 T\0t\0",
    ":100644 100644 e8823e1 0000000 M\0q\"q\0",
    "2\t2\ta b\0-\t-\tbin\0",
    "0\t0\t\0old\0new\0",
    "1\t1\tt\0",
    "1\t1\tq\"q\0",
    "\0",
    "diff --git a/a b b/a b\nindex 4cb29ea..a9beb14 100644\n--- a/a b\t\n+++ b/a b\t\n",
    "@@ -1,3 +1,3 @@\n one\n-two\n-three\n+diff --git a/x b/x\n+@@ -1 +1 @@\n",
    "\\ No newline at end of file\n",
    "diff --git a/bin b/bin\nindex d5d0b8b..4a27031 100644\nBinary files a/bin and b/bin differ\n",
    "diff --git a/old b/new\nsimilarity index 100%\nrename from old\nrename to new\n",
    "diff --git a/t b/t\ndeleted file mode 100644\n--- a/t\n+++ /dev/null\n@@ -1 +0,0 @@\n-t\n",
    "diff --git a/t b/t\nnew file mode 120000\n--- /dev/null\n+++ b/t\n@@ -0,0 +1 @@\n+f\n",
    "\\ No newline at end of file\n",
    "diff --git \"a/q\\\"q\" \"b/q\\\"q\"\n--- \"a/q\\\"q\"\n+++ \"b/q\\\"q\"\n@@ -7 +7 @@ f()\n-5\n+five\n",
);

#[test]
fn patches_belong_to_the_files_their_headers_name() {
    let patch = parse(OUTPUT.as_bytes());
    assert!(patch.complete);
    let names: Vec<_> = patch.files.iter().map(|file| file.path).collect();
    assert_eq!(names, [&b"a b"[..], b"bin", b"new", b"t", b"q\"q"]);
    let [first, binary, renamed, link, quoted] = &*patch.files else {
        panic!()
    };
    // Lines that look like headers are lines.
    let texts: Vec<_> = first.lines.iter().map(|line| line.text).collect();
    assert_eq!(texts[4], b"diff --git a/x b/x");
    assert_eq!(texts[5], b"@@ -1 +1 @@");
    assert_eq!(first.lines[5].mark, Mark::Added);
    assert_eq!(first.lines[5].new, Some(3));
    assert_eq!(first.counts, Some((2, 2)));
    assert_eq!((binary.counts, binary.lines.len()), (None, 0));
    assert_eq!(renamed.status, Status::Renamed);
    assert_eq!(renamed.old_path, Some(&b"old"[..]));
    assert_eq!(link.lines.len(), 4);
    assert_eq!(quoted.lines[1].old, Some(7));
}

#[test]
fn output_cut_anywhere_never_gives_a_line_to_another_file() {
    let whole = parse(OUTPUT.as_bytes());
    for end in 0..OUTPUT.len() {
        let cut = parse(&OUTPUT.as_bytes()[..end]);
        for (file, whole) in cut.files.iter().zip(&whole.files) {
            assert_eq!(file.path, whole.path, "cut at {end}");
            let kept = file.lines.len().saturating_sub(1);
            assert_eq!(file.lines[..kept], whole.lines[..kept], "cut at {end}");
        }
    }
}

#[test]
fn a_patch_of_an_unknown_file_ends_the_reading() {
    let strange = OUTPUT.replace("diff --git a/bin b/bin", "diff --git a/other b/other");
    let patch = parse(strange.as_bytes());
    assert!(!patch.complete);
    assert!(patch.files[0].patched);
    assert!(
        patch.files[1..]
            .iter()
            .all(|file| !file.patched && file.lines.is_empty())
    );
    for nonsense in [
        "",
        ":",
        ":\0",
        ":a\0b",
        "\0\0\0",
        "1\t2",
        "x\0",
        "diff --git a/x b/x\n",
    ] {
        assert!(
            parse(nonsense.as_bytes())
                .files
                .iter()
                .all(|file| !file.patched)
        );
    }
}
