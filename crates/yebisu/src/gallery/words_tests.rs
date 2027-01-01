use super::*;
use yebisu_scene_wire::GalleryTool;

fn notes() -> GalleryItem {
    GalleryItem {
        key: "mods:me/notes/".into(),
        name: "Notes".into(),
        author: "me".into(),
        summary: "Writes things down".into(),
        ..GalleryItem::default()
    }
}

#[test]
fn letters_that_hide_or_move_others_are_seen() {
    assert_eq!(plain("a\u{202e}b\u{200b}c\u{7}d"), "a�b�c�d");
    assert_eq!(plain(" one\r\ntwo\tthree "), "one\ntwo three");
    assert_eq!(line("one\ntwo"), "one two");
    // An emoji of several, and Japanese text, stay as they are.
    let family = "👨\u{200d}👩\u{200d}👧 日本語のメモ";
    assert_eq!(plain(family), family);
    assert_eq!(plain("pay\u{200d}pal"), "pay�pal");
}

#[test]
fn an_item_keeps_its_key_and_always_has_a_name() {
    let odd = "mods:me/no\u{200b}tes/";
    let item = item(GalleryItem {
        key: odd.into(),
        name: " \n ".into(),
        ..notes()
    });
    assert_eq!(item.key, odd);
    assert_eq!(item.name, "mods:me/no�tes/");
}

#[test]
fn facts_keep_what_the_host_has_to_get_back() {
    let facts = facts(GalleryFacts {
        hash: "a\u{200b}b".into(),
        picture: "/a\u{200b}b.png".into(),
        runs: vec!["g\u{202e}it".into(), String::new()],
        ..GalleryFacts::default()
    });
    assert_eq!(facts.hash, "a\u{200b}b");
    assert_eq!(facts.picture, "/a\u{200b}b.png");
    assert_eq!(facts.runs, ["g�it"]);
}

#[test]
fn a_row_says_everything_it_shows() {
    let mut item = notes();
    assert_eq!(spoken(&item, false), "Notes, Mod by me. Writes things down");
    item.installed = true;
    assert_eq!(state(&item, false), Some("Installed"));
    item.update = true;
    assert_eq!(state(&item, false), Some("Update"));
    item.open = true;
    assert_eq!(state(&item, false), Some("Open"));
    assert_eq!(
        spoken(&item, true),
        "Notes, Mod by me, Stopped. Writes things down"
    );
    item.stopped = true;
    assert_eq!(state(&item, false), Some("Stopped"));
}

#[test]
fn what_is_missing_on_the_host_is_a_reason_and_what_is_there_is_none() {
    let tool = |name: &str, missing| GalleryTool {
        name: name.into(),
        command: format!("brew install {name}").trim().into(),
        missing,
    };
    let facts = GalleryFacts {
        tools: vec![tool("there", false), tool("jq", true), tool("", true)],
        ..GalleryFacts::default()
    };
    let mut item = notes();
    item.tried = "Loads".into();
    assert_eq!(
        obstacles(&item, &facts, "studio"),
        [
            "It wants jq, which is not on studio. This installs it there: brew install jq",
            "Its documents ask you to run this on studio: brew install",
        ]
    );
    item.tried = "Fails: no such module".into();
    let all = obstacles(&item, &facts, "studio");
    assert_eq!(
        all.last().map(String::as_str),
        Some("studio tried it: Fails: no such module")
    );
}
