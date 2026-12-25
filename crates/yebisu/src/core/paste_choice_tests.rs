//! What a paste takes from a clipboard with text, an image or both, and a
//! text paste on a link that ends, on Herdr 2.
use super::*;
use crate::clipboard_file::tests::Folder;
use gpui::{AppContext as _, Keystroke, VisualTestContext};

const ADDRESS: &str = "machine/t7";

fn write(cx: &mut TestAppContext, text: Option<&str>, image: bool) {
    let mut entries = Vec::new();
    entries.extend(text.map(|text| ClipboardEntry::String(text.to_owned().into())));
    if image {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png());
        entries.push(ClipboardEntry::Image(image));
    }
    cx.write_to_clipboard(ClipboardItem { entries });
}

/// A focused terminal at a full machine address. With `agent` its host says
/// that Claude runs there.
fn focused(cx: &mut TestAppContext, agent: bool) -> (Entity<Smoke>, &mut VisualTestContext, Probe) {
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let probe = Probe::default();
    let (backend, _) =
        core_mock::named(probe.clone(), ADDRESS).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.setup_input.text = "remote".into();
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, |this| {
        this.terminal.input.ready && this.handoff.stamp.is_some()
    });
    let status = agent.then(|| {
        serde_json::from_value(json!({"app":"claude","state":"idle","title":"Claude"}))
            .unwrap_or_else(|e| panic!("status: {e}"))
    });
    view.update(cx, |this, _| {
        let Some(core) = &this.terminal.core else {
            panic!("no Herdr 2 session");
        };
        core.statuses_mailbox()
            .publish(vec![sheprd_core_client::CoreStatus {
                address: ADDRESS.into(),
                status,
            }]);
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    (view, cx, probe)
}

/// Presses `chord` and returns what the terminal received, up to a letter
/// typed once the paste is over.
fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    probe: &Probe,
    chord: &'static str,
) -> Vec<String> {
    let keystroke = Keystroke::parse(chord).unwrap_or_else(|e| panic!("{chord}: {e}"));
    let before = probe.lock().inputs.len();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_key_down(
                &gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            this.terminal_key_up(&gpui::KeyUpEvent { keystroke }, window, cx);
        })
    });
    wait(view, cx, |this| this.handoff.workers == 0);
    key(view, cx, "<end>");
    wait(view, cx, |_| {
        let received = inputs(probe);
        received.len() > before && received.last().is_some_and(|last| last == b"<end>")
    });
    let received = inputs(probe).split_off(before);
    received
        .iter()
        .take(received.len() - 1)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect()
}

fn uploaded(index: usize) -> String {
    format!("/state\\ with\\ space/paste-{index}.png")
}

#[gpui::test]
fn issue_2099_control_v_pastes_text_into_an_agent_on_herdr_2(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    write(cx, Some("paste-probe"), false);
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), ["paste-probe"]);
    write(cx, None, false);
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), ["\u{16}"]);
    assert!(probe.lock().puts.is_empty());
}

#[gpui::test]
fn issue_1758_control_v_attaches_the_ipads_image_to_an_agent(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    write(cx, None, true);
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), [uploaded(0)]);
    let state = probe.lock();
    assert_eq!(state.puts.len(), 1);
    assert_eq!(state.puts[0]["request"]["params"]["terminal"], ADDRESS);
}

/// Settings › Input, Control-V in an agent: To the program. The agent gets ^V
/// also with a picture on the clipboard, and nothing is uploaded.
#[gpui::test]
fn control_v_for_the_program_uploads_nothing(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    view.update(cx, |this, _| this.handoff.control_v_program = true);
    for (text, image) in [(Some("abc"), false), (None, true), (Some("abc"), true)] {
        write(cx, text, image);
        assert_eq!(press(&view, cx, &probe, "ctrl-v"), ["\u{16}"], "{text:?}");
    }
    assert!(probe.lock().puts.is_empty());
}

#[gpui::test]
fn issue_1758_control_v_in_a_shell_or_an_editor_stays_a_key(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, false);
    for (text, image) in [(Some("abc"), false), (None, true), (Some("abc"), true)] {
        write(cx, text, image);
        assert_eq!(press(&view, cx, &probe, "ctrl-v"), ["\u{16}"], "{text:?}");
    }
    assert!(probe.lock().puts.is_empty());
}

#[gpui::test]
fn issue_104_an_image_copied_with_its_path_is_attached(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    let names = [
        "/Users/a/Pictures/shot.png",
        "/Users/a/My Pictures/Screen Shot 1.PNG\n",
        "~/shot.jpeg",
        "shot.png",
        "file:///Users/a/Pictures/my%20shot.png",
        "https://example.com/a/shot.webp?width=640#top",
    ];
    for (index, name) in names.into_iter().enumerate() {
        write(cx, Some(name), true);
        assert_eq!(
            press(&view, cx, &probe, "cmd-v"),
            [uploaded(index)],
            "{name}"
        );
    }
    let state = probe.lock();
    assert_eq!(state.puts.len(), names.len());
    let bytes: Vec<u8> = serde_json::from_value(state.puts[0]["bytes"].clone())
        .unwrap_or_else(|e| panic!("bytes: {e}"));
    let image = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("image: {e}"));
    assert_eq!((image.width(), image.height()), (24, 32));
}

/// No agent there: Paste types the address, as it always did, and Paste
/// image is the way to the picture.
#[gpui::test]
fn a_picture_copied_with_its_address_gives_a_shell_the_address(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, false);
    for name in ["shot.png", "~/shot.jpeg", "https://example.com/a/shot.webp"] {
        write(cx, Some(name), true);
        assert_eq!(press(&view, cx, &probe, "cmd-v"), [name]);
    }
    assert!(probe.lock().puts.is_empty());
    assert_eq!(press(&view, cx, &probe, "cmd-shift-v"), [uploaded(0)]);
}

#[gpui::test]
fn issue_104_text_that_is_more_than_an_images_name_is_typed(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    // With an image: words, a file that is no image, a page's address.
    for text in [
        "shadow",
        "open shot.png",
        "/Users/a/notes.txt",
        "https://example.com/gallery",
    ] {
        write(cx, Some(text), true);
        assert_eq!(press(&view, cx, &probe, "cmd-v"), [text]);
    }
    // A name with no image to attach.
    write(cx, Some("/Users/a/Pictures/shot.png"), false);
    assert_eq!(
        press(&view, cx, &probe, "cmd-v"),
        ["/Users/a/Pictures/shot.png"]
    );
    assert!(probe.lock().puts.is_empty());
}

#[gpui::test]
fn issue_1285_paste_image_with_only_text_pastes_the_text_on_herdr_2(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, true);
    write(cx, Some("plain text"), false);
    assert_eq!(press(&view, cx, &probe, "cmd-shift-v"), ["plain text"]);
    assert!(probe.lock().puts.is_empty());
    let status = view.read_with(cx, |this, _| this.terminal.live.status.clone());
    assert!(!status.contains("No supported clipboard"), "{status}");
}

/// Copies a file as a file manager does: the file, and its name as text.
fn write_file(cx: &mut TestAppContext, folder: &Folder) {
    let path = folder.file("report 1.pdf", b"%PDF-1.7\n%%x");
    let paths = gpui::ExternalPaths([path].into_iter().collect());
    let entries = vec![
        ClipboardEntry::String("report 1.pdf".to_owned().into()),
        ClipboardEntry::ExternalPaths(paths),
    ];
    cx.write_to_clipboard(ClipboardItem { entries });
}

#[gpui::test]
fn issue_1867_control_v_pastes_a_copied_file_into_an_agent_only(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx, probe) = focused(cx, true);
    write_file(cx, &folder);
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), [uploaded(0)]);
    assert_eq!(
        probe.lock().puts[0]["request"]["params"]["name"],
        "report 1.pdf"
    );
    // The Files app copies no text beside a file.
    let alone = gpui::ExternalPaths([folder.path("report 1.pdf")].into_iter().collect());
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(alone)],
    });
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), [uploaded(1)]);
    let (view, cx, probe) = focused(cx, false);
    assert_eq!(press(&view, cx, &probe, "ctrl-v"), ["\u{16}"]);
    assert!(probe.lock().puts.is_empty());
}

#[gpui::test]
fn issue_1867_a_file_pasted_during_a_resize_is_not_its_name(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx, probe) = focused(cx, false);
    write_file(cx, &folder);
    view.update(cx, |this, cx| {
        let surface = this.terminal.live.surface.clone();
        let (cols, rows) = surface.map_or((0, 0), |s| (s.frame.width, s.frame.height));
        let mut size = sheprd_client::ConnectOptions::default();
        size.surface_size.cols = cols + 1;
        size.surface_size.rows = rows;
        this.terminal.size = Some(size);
        this.start_paste(false, cx);
        this.terminal.size = None;
    });
    wait(&view, cx, |_| !probe.lock().inputs.is_empty());
    assert_eq!(inputs(&probe), [uploaded(0).into_bytes()]);
}

/// A shell would run the text: it gets nothing, and the notice says why.
#[gpui::test]
fn paste_image_with_only_text_sends_a_shell_nothing_on_herdr_2(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, false);
    write(cx, Some("rm notes\n"), false);
    let nothing: [&str; 0] = [];
    assert_eq!(press(&view, cx, &probe, "cmd-shift-v"), nothing);
    assert!(probe.lock().puts.is_empty());
    let notice = view.read_with(cx, |this, _| this.paste_notice_text().map(str::to_owned));
    assert_eq!(
        notice.as_deref(),
        Some("No supported clipboard representation")
    );
}

/// An image waits for no frame of the new size either, unless keys typed
/// before it still do.
#[gpui::test]
fn review_14725627305_an_image_paste_during_a_resize_arrives(cx: &mut TestAppContext) {
    let (view, cx, probe) = focused(cx, false);
    write(cx, None, true);
    view.update(cx, |this, cx| {
        let surface = this.terminal.live.surface.clone();
        let (cols, rows) = surface.map_or((0, 0), |s| (s.frame.width, s.frame.height));
        let mut size = sheprd_client::ConnectOptions::default();
        size.surface_size.cols = cols + 1;
        size.surface_size.rows = rows;
        this.terminal.size = Some(size);
        this.start_paste(false, cx);
        assert!(!this.terminal.input.ready, "nothing is pending");
        let status = &this.terminal.live.status;
        assert!(!status.contains("refused"), "{status}");
        this.terminal.size = None;
    });
    key(&view, cx, "x");
    wait(&view, cx, |_| probe.lock().inputs.len() == 2);
    assert_eq!(inputs(&probe), [uploaded(0).into_bytes(), b"x".to_vec()]);
}

/// #435: dictated text pasted at the moment the link ends. It arrives whole
/// or not at all, the app goes on, and the next link gets the next paste.
#[gpui::test]
fn issue_435_a_text_paste_on_an_ending_link_is_no_crash(cx: &mut TestAppContext) {
    const DICTATED: &str = "日本語 dictation\nline two";
    let received =
        |probe: &Probe| String::from_utf8_lossy(&inputs(probe).concat()).replace('\r', "\n");
    // The paste goes out before the link ended, after it but before a poll
    // saw that, and after yebisu knows.
    for known in ["before", "unseen", "known"] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        connect(&view, cx, probe.clone(), Control::default(), "ending");
        write(cx, Some(DICTATED), false);
        probe.close.store(true, Ordering::Release);
        if known == "known" {
            wait(&view, cx, |this| !this.terminal.live.connected);
        }
        let ended = |this: &Smoke| this.terminal.core.as_ref().is_some_and(|c| c.finished());
        while known == "unseen" && !view.read_with(cx, |this, _| ended(this)) {
            std::thread::sleep(Duration::from_millis(5));
        }
        start(&view, cx, false);
        wait(&view, cx, |this| !this.terminal.live.connected);
        wait(&view, cx, |_| probe.closed.load(Ordering::Acquire));
        let first = received(&probe);
        assert!(first.is_empty() || first == DICTATED, "{known}: {first:?}");
        let fresh = Probe::default();
        connect(&view, cx, fresh.clone(), Control::default(), "fresh");
        admit(&view, cx, false);
        wait(&view, cx, |_| !fresh.lock().inputs.is_empty());
        cx.run_until_parked();
        assert_eq!(received(&fresh), DICTATED, "{known}: the next link");
    }
}
