//! herdr-app issue 857: linked worktrees stand under their repository.
use super::*;
use model::snapshot_content;
use sheprd_client::protocol::{ClientShellSnapshot, ClientShellWorkspace};

/// Spaces of `(id, repository, linked)`.
fn snapshot(spaces: &[(String, &str, bool)]) -> ClientShellSnapshot {
    let mut snap = fixture();
    let first = snap.workspaces[0].clone();
    let tree = first.worktree.clone();
    snap.workspaces = spaces
        .iter()
        .enumerate()
        .map(|(at, (id, key, linked))| ClientShellWorkspace {
            workspace_id: id.clone(),
            number: at + 1,
            label: id.clone(),
            worktree: tree.clone().filter(|_| !key.is_empty()).map(|mut tree| {
                tree.key = (*key).into();
                tree.is_linked_worktree = *linked;
                tree
            }),
            ..first.clone()
        })
        .collect();
    snap
}

fn rows(spaces: &[(String, &str, bool)]) -> Vec<(String, bool)> {
    let state = SidebarState::default();
    let (rows, _) = snapshot_content("h", &snapshot(spaces), &state);
    rows.into_iter().map(|row| (row.id, row.nested)).collect()
}

#[test]
fn issue_857_every_worktree_of_200_spaces_is_under_its_repository() {
    let linked = |n: usize| (format!("wt{n}"), "repo/main", true);
    let mut spaces = vec![
        linked(0),
        ("main".to_owned(), "repo/main", false),
        ("notes".to_owned(), "", false),
    ];
    spaces.extend((1..198).map(linked));
    for reversed in [false, true] {
        if reversed {
            spaces.reverse();
        }
        let rows = rows(&spaces);
        assert_eq!(rows.len(), 200);
        let at = rows.iter().position(|(id, _)| id == "main");
        let at = at.unwrap_or_else(|| panic!("main"));
        assert!(!rows[at].1);
        let below = &rows[at + 1..at + 199];
        assert!(
            below
                .iter()
                .all(|(id, nested)| *nested && id.starts_with("wt"))
        );
        assert!(rows.contains(&("notes".into(), false)));
    }
}

#[test]
fn issue_857_a_worktree_without_one_main_space_stays_in_its_place() {
    let space = |id: &str, key, linked| (id.to_owned(), key, linked);
    let flat = |spaces: &[(String, &str, bool)]| {
        let rows = rows(spaces);
        let ids = spaces.iter().map(|(id, ..)| (id.clone(), false));
        assert_eq!(rows, ids.collect::<Vec<_>>());
    };
    flat(&[space("wt", "repo", true), space("other", "else", false)]);
    // Two spaces on the main checkout: nothing says which one it is from.
    flat(&[
        space("a", "repo", false),
        space("b", "repo", false),
        space("wt", "repo", true),
    ]);
}
