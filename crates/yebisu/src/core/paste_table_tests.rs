//! Herdr 2: what reaches the host and what is pasted, for each kind of thing
//! on the clipboard.
use super::*;
use crate::{
    clipboard_file::tests::Folder,
    handoff::pictures::HEIC_DECODER,
    handoff_clipboard::{
        board::Held,
        cases::{Expected, cases, decoded_heic},
    },
};

/// The table is about a pane with an agent, which looks at pictures. What a
/// shell gets instead is in `paste_choice_tests.rs`.
fn run_an_agent(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext) {
    let status = serde_json::from_value(json!({"app":"claude","state":"idle","title":"Claude"}))
        .unwrap_or_else(|e| panic!("status: {e}"));
    wait(view, cx, |this| this.terminal.input.destination.is_some());
    view.update(cx, |this, _| {
        let target = this
            .terminal
            .input
            .destination
            .as_ref()
            .map(|at| &at.target);
        let Some(crate::terminal::InputTarget::Pane(address)) = target else {
            panic!("no pane takes the keys");
        };
        let address = address.clone();
        let Some(core) = &this.terminal.core else {
            panic!("no Herdr 2 session");
        };
        core.statuses_mailbox()
            .publish(vec![sheprd_core_client::CoreStatus {
                address,
                status: Some(status),
            }]);
    });
}

#[gpui::test]
fn each_kind_of_clipboard_item_on_herdr_2(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "table-host");
    run_an_agent(&view, cx);
    HEIC_DECODER.with(|slot| slot.set(Some(decoded_heic)));
    for case in cases(&folder) {
        let what = case.what;
        let puts = probe.lock().puts.len();
        let pasted = probe.lock().inputs.len();
        let _held = Held::new(case.items);
        view.update(cx, |this, cx| {
            this.poll_paste_notice(Instant::now() + Duration::from_secs(60), cx);
        });
        admit(&view, cx, false);
        let refused = matches!(case.expected, Expected::Refused(_));
        wait(&view, cx, |this| {
            this.handoff.workers == 0 && (refused || probe.lock().inputs.len() > pasted)
        });
        let sent: Vec<(String, Vec<u8>)> = probe.lock().puts[puts..]
            .iter()
            .map(|put| {
                let name = put["request"]["params"]["name"].as_str();
                let bytes = serde_json::from_value(put["bytes"].clone());
                (
                    name.unwrap_or_default().to_owned(),
                    bytes.unwrap_or_else(|e| panic!("{what}: {e}")),
                )
            })
            .collect();
        let paths = |count: usize| {
            let path = |index| format!("/state\\ with\\ space/paste-{index}.png");
            (puts..puts + count).map(path).collect::<Vec<_>>().join(" ")
        };
        let notice = view.read_with(cx, |this, _| this.paste_notice_text().map(str::to_owned));
        let text = match case.expected {
            Expected::Text(text) => {
                assert_eq!(sent, [], "{what}");
                Some(text.to_owned())
            }
            Expected::Picture(width, height) => {
                assert_eq!(sent.len(), 1, "{what}");
                assert_eq!(sent[0].0, "paste.png", "{what}");
                let image =
                    image::load_from_memory_with_format(&sent[0].1, image::ImageFormat::Png)
                        .unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!((image.width(), image.height()), (width, height), "{what}");
                Some(paths(1))
            }
            Expected::Files(files) => {
                let count = files.len();
                let files = files
                    .into_iter()
                    .map(|(own, _, bytes)| (own.to_owned(), bytes));
                assert_eq!(sent, files.collect::<Vec<_>>(), "{what}");
                Some(paths(count))
            }
            Expected::Refused(reason) => {
                assert_eq!(sent, [], "{what}");
                assert_eq!(notice.as_deref(), Some(reason), "{what}");
                None
            }
        };
        if !refused {
            assert_eq!(notice, None, "{what}");
        }
        let text: Vec<_> = text.into_iter().map(String::into_bytes).collect();
        assert_eq!(inputs(&probe)[pasted..], text, "{what}");
    }
    HEIC_DECODER.with(|slot| slot.set(None));
}
