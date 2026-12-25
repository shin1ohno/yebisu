//! Ten copied files on Herdr 2 of which one fails, a terminal that goes away
//! between two of them, and names and paths that nobody can trust.
use super::{cancellations::trigger, *};
use crate::{clipboard_file::tests::Folder, clipboard_file::tests::picture};
use gpui::{AppLifecyclePhase, VisualTestContext};
use std::path::PathBuf;

fn copy(cx: &mut TestAppContext, paths: &[PathBuf]) {
    let paths = gpui::ExternalPaths(paths.iter().cloned().collect());
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(paths)],
    });
}

/// The names of the files that the host got.
fn sent(probe: &Probe) -> Vec<String> {
    let state = probe.lock();
    let name = |put: &serde_json::Value| put["request"]["params"]["name"].as_str().map(Into::into);
    state.puts.iter().filter_map(name).collect()
}

fn notice(view: &Entity<Smoke>, cx: &mut TestAppContext) -> String {
    view.read_with(cx, |this, _| {
        this.paste_notice_text().unwrap_or_default().to_owned()
    })
}

fn ten(folder: &Folder) -> (Vec<String>, Vec<PathBuf>) {
    let names: Vec<_> = (0..10).map(|n| format!("{n}.txt")).collect();
    let paths = names.iter().map(|name| folder.file(name, b"a")).collect();
    (names, paths)
}

/// The mock's paths of the ten files from its upload `first` on.
fn pasted(first: usize) -> Vec<u8> {
    let path = |n| format!("/state\\ with\\ space/paste-{n}.png");
    let paths: Vec<_> = (first..first + 10).map(path).collect();
    paths.join(" ").into_bytes()
}

/// Pastes and waits for the end of it.
fn paste(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    admit(view, cx, false);
    wait(view, cx, |this| this.handoff.workers == 0);
}

#[gpui::test]
fn one_of_ten_files_that_fails_keeps_all_from_the_terminal(cx: &mut TestAppContext) {
    for bad in [0, 2, 9] {
        let folder = Folder::new();
        let (names, paths) = ten(&folder);
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        connect(&view, cx, probe.clone(), Control::default(), "ten-host");
        copy(cx, &paths);
        // While they are read: the host gets none.
        assert!(std::fs::remove_file(&paths[bad]).is_ok());
        paste(&view, cx);
        assert_eq!(
            notice(&view, cx),
            format!("Paste refused: {bad}.txt is not downloaded, or is no file")
        );
        assert!(sent(&probe).is_empty() && inputs(&probe).is_empty());
        // While they are sent: those before it are there, none after it is.
        folder.file(&names[bad], b"a");
        for index in 0..bad {
            let reply = json!({"path": format!("/p/{index}"), "bytes": 1});
            probe.lock().replies.push_back(Some(reply));
        }
        let full = json!({"error":{"code":-32000,"message":"disk full"}});
        probe.lock().replies.push_back(Some(full));
        paste(&view, cx);
        assert_eq!(sent(&probe), names[..=bad]);
        assert!(inputs(&probe).is_empty());
        assert_eq!(
            notice(&view, cx),
            format!("{bad}.txt: disk full ({bad} of 10 files sent, none pasted)")
        );
        // The next Paste sends all ten again.
        paste(&view, cx);
        wait(&view, cx, |_| !inputs(&probe).is_empty());
        assert_eq!(sent(&probe)[bad + 1..], names);
        assert_eq!(inputs(&probe), [pasted(bad + 1)]);
    }
}

/// The host stored less than it was sent, for example on a full disk. The
/// person learns which file it was, and no other follows it.
#[gpui::test]
fn the_first_file_that_the_host_cut_is_the_last_one_sent(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [
        folder.file("a.txt", b"a"),
        folder.file("b.txt", b"bb"),
        folder.file("c.txt", b"c"),
    ];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.extend([
        Some(json!({"path":"/a","bytes":1})),
        Some(json!({"path":"/b","bytes":1})),
    ]);
    connect(&view, cx, probe.clone(), Control::default(), "cut-host");
    copy(cx, &paths);
    paste(&view, cx);
    assert!(inputs(&probe).is_empty());
    assert_eq!(
        notice(&view, cx),
        "b.txt: Paste failed: unexpected host answer (1 of 3 files sent, none pasted)"
    );
    assert_eq!(sent(&probe), ["a.txt", "b.txt"]);
}

/// Two copied files can have one name, and a TIFF becomes a PNG beside one of
/// its name. When the host has them at one path, one of them is lost.
#[gpui::test]
fn two_files_at_one_path_of_the_host_are_not_pasted(cx: &mut TestAppContext) {
    use image::ImageFormat::{Png, Tiff};
    let folder = Folder::new();
    let paths = [
        folder.file("shot.tiff", &picture(Tiff)),
        folder.file("shot.png", &picture(Png)),
    ];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "twin-host");
    copy(cx, &paths);
    paste(&view, cx);
    wait(&view, cx, |_| !inputs(&probe).is_empty());
    assert_eq!(sent(&probe), ["shot.png", "shot.png"]);
    let mut sizes = Vec::new();
    for put in &probe.lock().puts {
        sizes.push(put["bytes"].as_array().map_or(0, Vec::len));
    }
    for size in sizes {
        let reply = json!({"path":"/p/shot.png","bytes":size});
        probe.lock().replies.push_back(Some(reply));
    }
    paste(&view, cx);
    assert_eq!(inputs(&probe).len(), 1);
    assert_eq!(
        notice(&view, cx),
        "Paste refused: the host stored two files as one"
    );
}

/// What a host says about a file can be long; the name and the count stay.
#[gpui::test]
fn a_long_answer_of_the_host_hides_neither_the_file_nor_the_count(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let long = format!("start {} end.txt", "n".repeat(100));
    let paths = [folder.file("a", b"a"), folder.file(&long, b"b")];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    let words = format!("\u{1b}[2J\u{202e}no room {}", "x ".repeat(900));
    let refused = json!({"error":{"code":-32000,"message":words}});
    probe
        .lock()
        .replies
        .extend([Some(json!({"path":"/a","bytes":1})), Some(refused)]);
    connect(&view, cx, probe.clone(), Control::default(), "loud-host");
    copy(cx, &paths);
    paste(&view, cx);
    let said = notice(&view, cx);
    assert!(said.starts_with("start nnn"), "{said}");
    assert!(said.contains("nn end.txt: no room x"), "{said}");
    assert!(
        said.ends_with(" (1 of 2 files sent, none pasted)"),
        "{said}"
    );
    assert!(!said.contains(char::is_control) && !said.contains('\u{202e}'));
}

/// The words are for a person, not the name of a call.
#[gpui::test]
fn a_host_without_uploads_says_so_in_plain_words(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe {
        advertise: false,
        ..Probe::default()
    };
    connect(&view, cx, probe.clone(), Control::default(), "old-host");
    copy(cx, &[folder.file("a.txt", b"a")]);
    paste(&view, cx);
    assert_eq!(notice(&view, cx), "Paste failed: this host takes no files");
    assert!(inputs(&probe).is_empty());
}

/// Between two files and during the last one, for ways that differ: a
/// selection, another tab, another host, the background, a link that ends
/// and a program that ends.
#[gpui::test]
fn a_terminal_that_goes_away_between_files_gets_nothing(cx: &mut TestAppContext) {
    for at in [1, 2] {
        for way in ["select", "tab", "host", "background", "link", "end"] {
            let folder = Folder::new();
            let paths = ["a", "b", "c"].map(|name| folder.file(name, b"x"));
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let probe = Probe::default();
            for index in 0..at {
                let reply = json!({"path": format!("/p/{index}"), "bytes": 1});
                probe.lock().replies.push_back(Some(reply));
            }
            probe.lock().replies.push_back(None);
            connect(&view, cx, probe.clone(), Control::default(), "cancel-host");
            copy(cx, &paths);
            admit(&view, cx, false);
            key(&view, cx, "typed");
            wait(&view, cx, |_| probe.lock().puts.len() == at + 1);
            match way {
                "select" => trigger(&view, cx, 1),
                "tab" => trigger(&view, cx, 6),
                "host" => trigger(&view, cx, 9),
                "background" => view.update(cx, |this, cx| {
                    this.lifecycle(AppLifecyclePhase::Background, cx);
                }),
                "link" => probe.close.store(true, Ordering::Release),
                _ => {
                    probe.end.store(true, Ordering::Release);
                    wait(&view, cx, |this| this.handoff.stamp.is_none());
                }
            }
            if way != "link" {
                release(&probe, at);
            }
            wait(&view, cx, |this| this.handoff.workers == 0);
            assert!(inputs(&probe).is_empty(), "{way} at {at}");
            assert_eq!(sent(&probe).len(), at + 1, "{way} at {at}");
            view.read_with(cx, |this, _| {
                assert!(this.handoff.held.is_empty(), "{way} at {at}");
                assert!(!this.handoff.preparing, "{way} at {at}");
            });
            assert!(!notice(&view, cx).is_empty(), "{way} at {at}: no word");
        }
    }
}

#[gpui::test]
fn a_second_paste_meanwhile_is_refused_and_the_keys_keep_their_order(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = ["a", "b"].map(|name| folder.file(name, b"x"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.extend([None, None]);
    connect(&view, cx, probe.clone(), Control::default(), "twice-host");
    copy(cx, &paths);
    admit(&view, cx, false);
    key(&view, cx, "one");
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    release(&probe, 0);
    wait(&view, cx, |_| probe.lock().puts.len() == 2);
    key(&view, cx, "two");
    start(&view, cx, false);
    assert_eq!(
        notice(&view, cx),
        "Paste refused: the one before is not finished"
    );
    // It was typed after what was not pasted, so it does not go alone.
    key(&view, cx, "after");
    release(&probe, 1);
    wait(&view, cx, |_| probe.lock().inputs.len() == 3);
    wait(&view, cx, |this| this.handoff.workers == 0);
    key(&view, cx, "next");
    wait(&view, cx, |_| probe.lock().inputs.len() >= 4);
    let expected = ["/released-0.png /released-1.png", "one", "two", "next"];
    assert_eq!(
        inputs(&probe),
        expected.map(|text| text.as_bytes().to_vec())
    );
    assert_eq!(sent(&probe).len(), 2);
}

/// The connection's worker can know of another pane or tab before the app
/// does. It gives neither the paths, and it ends the paste itself.
#[gpui::test]
fn another_pane_that_the_app_has_not_seen_yet_gets_no_paths(cx: &mut TestAppContext) {
    use crate::core::Command;
    for other in [Command::Split, Command::NewTab] {
        let folder = Folder::new();
        let paths = ["a", "b"].map(|name| folder.file(name, b"x"));
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        let first = json!({"path":"/p/0","bytes":1});
        probe.lock().replies.extend([Some(first), None]);
        connect(&view, cx, probe.clone(), Control::default(), "ahead-host");
        copy(cx, &paths);
        admit(&view, cx, false);
        wait(&view, cx, |_| probe.lock().puts.len() == 2);
        let (inbox, generation, then, ticket) = view.update(cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let sent = core.is_some_and(|core| core.send(other).is_ok());
            assert!(sent);
            (
                this.terminal.link.inbox.clone(),
                this.terminal.link.generation,
                this.handoff.stamp.clone().map(|stamp| stamp.destination),
                this.handoff.core_ticket.clone(),
            )
        });
        // From here on the app does not look.
        let until = |ready: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            while !ready() {
                assert!(Instant::now() < end, "it did not come");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        until(&|| {
            let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            let now = crate::terminal_input::destination(&live, generation);
            now.is_some() && now != then
        });
        release(&probe, 1);
        until(&|| ticket.as_ref().is_some_and(|ticket| ticket.is_finished()));
        wait(&view, cx, |this| this.handoff.workers == 0);
        assert!(inputs(&probe).is_empty());
        assert!(notice(&view, cx).starts_with("Paste cancelled"));
    }
}
