use crate::host_files::reader::{Output, Run};
use gpui::TestAppContext;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The palette's way to the files sheet: typed words offer it, and it opens
/// for the focused terminal's folder and takes the keys.
#[gpui::test]
fn typed_words_open_the_terminals_folder(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = super::support::connected(cx, core);
        let scripts: Arc<Mutex<Vec<String>>> = Arc::default();
        let sent = scripts.clone();
        let run: Run = Arc::new(move |_, script, _, _| {
            sent.lock()
                .unwrap_or_else(|e| panic!("{e}"))
                .push(script.to_owned());
            Ok(Output::default())
        });
        view.update(cx, |this, _| {
            let host = this.terminal.reconnect.target.clone();
            this.setup.hosts.push(host);
            this.shell.files_sheet.run = Some(run);
        });
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        assert!(cx.debug_bounds("palette-files").is_none(), "shown unasked");
        cx.simulate_input("browse files");
        cx.run_until_parked();
        assert!(cx.debug_bounds("palette-files").is_some());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("action-palette").is_none());
        assert!(cx.debug_bounds("files-sheet").is_some());
        let deadline = Instant::now() + Duration::from_secs(5);
        while scripts.lock().is_ok_and(|scripts| scripts.is_empty()) {
            assert!(Instant::now() < deadline, "nothing was asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        let first = scripts.lock().map(|scripts| scripts[0].clone());
        assert!(first.is_ok_and(|script| script.contains("check-ignore")));
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds("files-sheet").is_none());
    }
}
