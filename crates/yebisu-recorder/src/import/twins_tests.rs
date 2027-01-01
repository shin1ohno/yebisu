use crate::import::{
    Voice,
    test_support::{Home, Kept, THREAD, codex_header, codex_row, ok, rollout, some},
};
use serde_json::json;
use std::fs;

fn say(second: u32, text: &str) -> String {
    let message = json!({ "type": "message", "role": "user", "content": text });
    codex_row("response_item", second, message)
}

fn thread(texts: &[&str]) -> String {
    let rows = (1..).zip(texts).map(|(second, text)| say(second, text));
    codex_header() + &rows.collect::<String>()
}

fn human(kept: &Kept) -> Vec<&str> {
    let mut texts = kept.texts(Voice::Human);
    texts.sort_unstable();
    texts
}

#[test]
fn two_files_of_one_thread_do_not_replace_each_other() {
    let home = Home::new();
    let live = home.codex(&rollout("sessions/2026/12/21"));
    let archived = home.codex(&rollout("archived_sessions"));
    home.write(&live, thread(&["alpha"]));
    home.write(&archived, thread(&["beta"]));
    let mut kept = Kept::default();
    assert_eq!(home.pass(&mut kept).read, 2);
    assert_eq!(human(&kept), ["alpha", "beta"]);
    for _ in 0..3 {
        assert_eq!(home.pass(&mut kept).read, 0);
    }
    // The live one has the thread's name; both say whose they are.
    let of = |text: &str| {
        let (_, line) = some(kept.lines.iter().find(|(_, line)| line.text == text));
        let begun = kept.begun.iter().find(|(uid, ..)| *uid == line.place.uid);
        some(begun).1.clone()
    };
    assert_eq!(of("alpha").address, THREAD);
    assert_eq!(of("beta").address, rollout("archived_sessions"));
    assert_eq!(of("beta").labels["thread"], THREAD);

    home.append(&live, &say(5, "gamma"));
    assert_eq!(home.pass(&mut kept).rows, 1);
    // Compressed, the other one is the same record as before.
    home.write(
        &home.codex(&format!("{}.zst", rollout("archived_sessions"))),
        ok(zstd::encode_all(
            (thread(&["beta"]) + &say(6, "delta")).as_bytes(),
            3,
        )),
    );
    ok(fs::remove_file(&archived));
    assert_eq!(home.pass(&mut kept).rows, 1);
    assert_eq!(human(&kept), ["alpha", "beta", "delta", "gamma"]);
    assert!(kept.forgotten.is_empty());
}

#[test]
fn a_copy_is_not_read_twice() {
    let home = Home::new();
    let old = thread(&["one", "two"]);
    let archived = home.codex(&format!("{}.zst", rollout("archived_sessions")));
    home.write(&archived, ok(zstd::encode_all(old.as_bytes(), 3)));
    let mut kept = Kept::default();
    home.pass(&mut kept);
    // Taken out of the archive by a copy, and gone on with.
    let live = home.codex(&rollout("sessions/2026/12/21"));
    home.write(&live, &old);
    home.append(&live, &say(3, "three"));
    let mut importer = home.importer();
    let mut rows = |kept: &mut Kept| {
        let pace = crate::import::test_support::whole();
        ok(importer.pass(&crate::import::test_support::StandIn, kept, pace)).rows
    };
    assert_eq!(rows(&mut kept), 1);
    assert_eq!(rows(&mut kept), 0);
    home.append(&live, &say(4, "four"));
    assert_eq!(rows(&mut kept), 1);
    assert_eq!(human(&kept), ["four", "one", "three", "two"]);
    let uid = kept.begun[0].0;
    assert!(kept.begun.iter().all(|(begun, ..)| *begun == uid));
}
