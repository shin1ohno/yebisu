//! The recent terminals and folded agents survive a restart, and a file that
//! cannot be read costs neither.
use super::*;
use std::fs;

fn root(test: &str) -> PathBuf {
    std::env::temp_dir().join(format!("yebisu-recents-{test}-{}", std::process::id()))
}

fn kept() -> Kept {
    let mut kept = Kept::default();
    for (host, session, address, at) in [
        ("pro-dev", "default", "t7", 5),
        ("mini", "boot-1", "w1:p1", 9),
    ] {
        assert!(kept.recents.note(host, session, address, at).is_ok());
    }
    kept.folded.insert(AgentIdentity {
        host: "pro-dev".into(),
        kind: HerdrKind::Herdr2,
        pane: "default\0t7".into(),
    });
    kept.fitted.insert("mini".into());
    kept
}

#[test]
fn recent_terminals_and_folds_survive_a_restart() -> Result<()> {
    let root = root("restart");
    let _ = fs::remove_dir_all(&root);
    assert_eq!(Kept::load(&root)?, Kept::default(), "no file yet");
    let kept = kept();
    kept.save(&root)?;
    let loaded = Kept::load(&root)?;
    assert_eq!(loaded, kept);
    assert_eq!(loaded.recents.last_used("pro-dev", "default", "t7"), 5);
    assert!(!root.join(PENDING).exists());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_broken_or_huge_file_is_refused_and_a_broken_entry_left_out() -> Result<()> {
    let root = root("broken");
    fs::create_dir_all(&root)?;
    fs::write(root.join(FILE), b"{not json")?;
    assert!(Kept::load(&root).is_err());
    fs::write(root.join(FILE), vec![b' '; MAX_FILE as usize + 1])?;
    assert!(Kept::load(&root).is_err());
    let mut value = kept().to_json();
    value["folded"] = json!([
        {"host": "", "herdr": 2, "pane": "x"},
        {"host": "a", "herdr": 3, "pane": "x"},
        {"host": "a", "herdr": 1, "pane": "y"},
    ]);
    fs::write(root.join(FILE), value.to_string())?;
    let loaded = Kept::load(&root)?;
    assert_eq!(loaded.folded.len(), 1);
    assert_eq!(loaded.recents.iter().count(), 2);
    fs::remove_dir_all(root)?;
    Ok(())
}
