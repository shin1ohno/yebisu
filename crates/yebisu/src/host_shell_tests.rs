use super::*;

/// The choice is there after a relaunch, and a broken file is left as it is.
#[test]
fn issue_2000_a_hosts_shell_is_kept_in_a_file() {
    let root = std::env::temp_dir().join(format!("yebisu-shells-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let choose = |known: &mut Option<Shells>, host, path| {
        choose_in(known, Some(&root), host, path).unwrap_or_else(|e| panic!("{e}"));
    };
    let mut known = None;
    choose(&mut known, "mini", "/usr/bin/fish");
    choose(&mut known, "studio", "/bin/zsh");
    choose(&mut known, "studio", "");
    let kept = load(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        kept,
        Shells::from([("mini".into(), "/usr/bin/fish".into())])
    );
    for broken in ["{", "[]", r#"{"version": 2, "shells": {}}"#] {
        std::fs::write(root.join(FILE), broken).unwrap_or_else(|e| panic!("{e}"));
        let mut relaunched = None;
        assert!(choose_in(&mut relaunched, Some(&root), "mini", "/bin/sh").is_err());
        let left = std::fs::read_to_string(root.join(FILE));
        assert_eq!(left.ok().as_deref(), Some(broken));
    }
    let _ = std::fs::remove_dir_all(&root);
}
