use super::*;
use gpui::{AppContext as _, TestAppContext};

fn directory(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-own-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn command(name: &str) -> Option<OwnCommand> {
    OwnCommand::new(Menu::New, name, vec!["pi".into(), "--x y".into()])
}

#[gpui::test]
fn own_commands_are_kept_and_the_last_change_is_the_one_saved(cx: &mut TestAppContext) {
    let root = directory("kept");
    let view = cx.new(Smoke::new);
    let changed = view.update(cx, |this, cx| {
        this.put_own_command(None, command("early"), cx)
    });
    assert!(!changed, "nothing is written before the file was read");
    view.update(cx, |this, cx| {
        this.open_own_commands_in(Some(root.clone()), cx)
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert!(this.put_own_command(None, command("one"), cx));
        assert!(this.put_own_command(None, command("two"), cx));
        assert!(this.put_own_command(Some(0), command("ONE"), cx));
        assert!(this.put_own_command(Some(1), None, cx));
        assert!(!this.put_own_command(None, None, cx));
    });
    cx.run_until_parked();
    let kept = load(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(kept, command("ONE").into_iter().collect::<Vec<_>>());
    // A file this build does not understand is left alone.
    std::fs::write(root.join(FILE), r#"{"version":2}"#).unwrap_or_else(|e| panic!("{e}"));
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.open_own_commands_in(Some(root.clone()), cx)
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert!(this.terminal.live.status.contains(UNREAD));
        assert!(!this.put_own_command(None, command("lost"), cx));
    });
    let file = std::fs::read_to_string(root.join(FILE)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(file, r#"{"version":2}"#);
    let _ = std::fs::remove_dir_all(root);
}
