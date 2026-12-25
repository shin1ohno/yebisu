//! Several files of which only some reach the host, and a paste whose
//! terminal is left or not ready.
use super::{
    file_put::{Copied, names},
    *,
};

const NAMES: [&str; 3] = ["a.txt", "b.txt", "c.txt"];

/// A connected view with three copied files.
fn three(cx: &mut gpui::VisualTestContext, view: &Entity<Smoke>, host: &str) -> (Probe, Copied) {
    let probe = Probe::default();
    connect(view, cx, probe.clone(), Control::default(), host);
    let copied = Copied::new(cx, NAMES[0], b"hello");
    for name in &NAMES[1..] {
        std::fs::write(copied.path(name), b"hello").unwrap_or_else(|e| panic!("{e}"));
    }
    copied.copy(cx, &NAMES, None);
    (probe, copied)
}

fn notice(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext) -> String {
    view.update(cx, |this, _| {
        this.paste_notice_text().unwrap_or_default().to_owned()
    })
}

#[gpui::test]
fn issue_629_a_refusal_after_some_files_says_how_many_went(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (probe, _copied) = three(cx, &view, "file-partial");
    let full = json!({"error":{"code":-32000,"message":"no space left","data":{"kind":"io"}}});
    for reply in [json!({"path":"/p/a.txt","bytes":5}), full] {
        probe.lock().replies.push_back(Some(reply));
    }
    admit(&view, cx, false);
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert_eq!(names(&probe), NAMES[..2], "nothing follows a refusal");
    assert!(inputs(&probe).is_empty(), "a part of them was pasted");
    assert_eq!(
        notice(&view, cx),
        "b.txt: no space left (1 of 3 files sent, none pasted)"
    );
    view.update(cx, |this, _| {
        assert_ne!(this.terminal.live.status, "Sending files");
    });
}

#[gpui::test]
fn issue_629_a_paste_whose_terminal_is_left_sends_no_more_files(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (probe, _copied) = three(cx, &view, "file-left");
    probe.lock().replies.push_back(None);
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    view.update(cx, |this, cx| {
        this.handoff.cancel();
        this.poll_terminal(cx);
    });
    probe
        .lock()
        .releases
        .push((0, json!({"path":"/p/a.txt","bytes":5})));
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert_eq!(names(&probe), NAMES[..1], "the rest went to the host");
    assert_eq!(notice(&view, cx), "Paste cancelled: the terminal changed");
    // Input goes in order, so what was pasted would come before this key.
    key(&view, cx, "typed");
    wait(&view, cx, |_| !inputs(&probe).is_empty());
    assert_eq!(inputs(&probe), [b"typed".to_vec()]);
}

#[gpui::test]
fn issue_810_a_paste_before_the_terminal_is_ready_says_so(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (probe, _copied) = three(cx, &view, "file-not-ready");
    wait_for(&view, cx, |this, _| input_frame_ready(this));
    view.update(cx, |this, cx| {
        let inbox = this.terminal.link.inbox.clone();
        let _publishing = inbox.lock().unwrap_or_else(|e| e.into_inner());
        this.terminal.input.ready = false;
        // A key that waits for the next frame: the paste must not pass it.
        let stamp = this.handoff.stamp.as_ref();
        let destination = stamp.unwrap_or_else(|| panic!("stamp")).destination.clone();
        this.send_terminal(GeneratedInput {
            destination,
            event: sheprd_backend::ClientPaneInputEvent::Paste("typed".into()),
        });
        assert!(this.terminal.input.holds_back());
        this.start_paste(false, cx);
    });
    assert_eq!(
        notice(&view, cx),
        "Paste refused: the terminal is not ready"
    );
    assert!(probe.lock().puts.is_empty());
}
