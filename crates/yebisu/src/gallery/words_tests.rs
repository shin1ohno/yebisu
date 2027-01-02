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
    // Spaces of every kind are one in a sentence, and no room to hide behind.
    assert_eq!(plain("a\u{a0}b\u{2003}c"), "a b c");
    let far = plain(&format!("a{}b{}c", "\n".repeat(900), " ".repeat(900)));
    assert!(far.len() < 40, "{far:?}");
}

#[test]
fn a_long_line_is_laid_out_in_pieces() {
    let long = plain(&"ב".repeat(32_000));
    let most = long.split('\n').map(|line| line.chars().count()).max();
    assert_eq!(most, Some(1_000));
    assert_eq!(long.replace('\n', "").chars().count(), 32_000);
}

/// Whatever the host says, and wherever it stands.
#[test]
fn no_text_has_a_line_that_stops_the_screen() {
    let long = "ש".repeat(9_000);
    let many = || vec![long.clone(); 2];
    let facts = facts(GalleryFacts {
        source: long.clone(),
        licence: long.clone(),
        runs: vec!["ש".repeat(100); 200],
        notes: many(),
        tools: vec![GalleryTool {
            name: long.clone(),
            command: long.clone(),
            missing: true,
        }],
        ..GalleryFacts::default()
    });
    let item = item(GalleryItem {
        name: long.clone(),
        summary: long.clone(),
        tried: format!("Fails: {long}"),
        ..notes()
    });
    let rows = super::super::parts::rows(&facts, None);
    let rows = rows.into_iter().map(|(_, value)| fitted(&value));
    let rest = [item.name.clone(), item.summary.clone()];
    let all = rows.chain(rest).chain(obstacles(&item, &facts, "studio"));
    for text in all {
        let most = text.split('\n').map(|line| line.chars().count()).max();
        // With the words of yebisu around it.
        assert!(most.is_some_and(|most| most < 1_200), "{most:?}");
    }
}

#[test]
fn a_line_is_laid_out_in_short_pieces() {
    let line = "é".repeat(2 * MOST_IN_LINE + 1);
    let all: Vec<&str> = pieces(&line).collect();
    assert_eq!(all.len(), 3);
    assert_eq!(all.concat(), line);
    assert_eq!(pieces("").collect::<Vec<_>>(), [""]);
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
