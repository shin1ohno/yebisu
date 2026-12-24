//! Linked worktrees under their repository's space (herdr-app issue 857).
//! Herdr 1 names each space's repository, so the order needs no git and is
//! the same every time.
use sheprd_client::protocol::ClientShellWorkspace;

/// The spaces in the daemon's order, each linked worktree moved right after
/// the space of its main checkout; true for a moved one. When several spaces
/// have that checkout open nothing says which one it was made from, so it
/// stays where the daemon has it, as without one.
pub(super) fn ordered(spaces: &[ClientShellWorkspace]) -> Vec<(&ClientShellWorkspace, bool)> {
    let key = |space: &ClientShellWorkspace, linked: bool| {
        let tree = space.worktree.as_ref()?;
        let ours = tree.is_linked_worktree == linked && !tree.key.is_empty();
        ours.then(|| tree.key.clone())
    };
    let mut mains = std::collections::BTreeMap::new();
    for space in spaces {
        if let Some(key) = key(space, false) {
            *mains.entry(key).or_insert(0) += 1;
        }
    }
    let mut below = std::collections::BTreeMap::<String, Vec<&ClientShellWorkspace>>::new();
    let mut tops = Vec::new();
    for space in spaces {
        match key(space, true).filter(|key| mains.get(key) == Some(&1)) {
            Some(key) => below.entry(key).or_default().push(space),
            None => tops.push(space),
        }
    }
    let mut rows = Vec::with_capacity(spaces.len());
    for space in tops {
        rows.push((space, false));
        let nested = key(space, false).and_then(|key| below.remove(&key));
        rows.extend(nested.into_iter().flatten().map(|space| (space, true)));
    }
    rows
}
