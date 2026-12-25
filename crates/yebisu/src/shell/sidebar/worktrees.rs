//! Linked worktrees under their repository's space (herdr-app issue 857).
//! Herdr 1 names each space's repository; a Herdr 2 host is asked for it
//! (`herdr2_frame/names.py`).

/// The spaces in their own order, each linked worktree moved right after the
/// space of its main checkout; true for a moved one. `tree` tells a space's
/// repository and whether it is a linked worktree of it. When several spaces
/// have the main checkout open nothing says which one a worktree was made
/// from, so it stays where it is, as without one.
pub(crate) fn ordered<'a, T>(
    spaces: &'a [T],
    tree: impl Fn(&'a T) -> Option<(&'a str, bool)>,
) -> Vec<(&'a T, bool)> {
    let key = |space, linked| {
        let (repository, is_linked) = tree(space)?;
        (is_linked == linked && !repository.is_empty()).then_some(repository)
    };
    let mut mains = std::collections::BTreeMap::new();
    for space in spaces {
        if let Some(key) = key(space, false) {
            *mains.entry(key).or_insert(0) += 1;
        }
    }
    let mut below = std::collections::BTreeMap::<&str, Vec<&T>>::new();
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
        let nested = key(space, false).and_then(|key| below.remove(key));
        rows.extend(nested.into_iter().flatten().map(|space| (space, true)));
    }
    rows
}
