use super::{Item, MOST, choose, in_order, items, merge_these};
use crate::store::{
    Cover, Store, TextInfo,
    support::{ok, some, uid},
};
use yebisu_recall::model::Moment;

/// Puts everything into one file, however little there is.
pub(crate) fn merge_all(store: &Store) {
    let texts = store.texts();
    let chosen = some(in_order(ok(items(store, &texts))));
    if chosen.len() > 1 {
        assert!(ok(merge_these(&texts, &chosen)));
    }
}

/// A file of so many bytes with segments of terminals in it.
fn file(id: u64, len: u64, covers: &[(u8, u32, u32)]) -> Item {
    let covers = covers.iter().map(|(of, first, last)| Cover {
        segments: Some((*first, *last)),
        until: Some(Moment(u64::from(*last))),
        ..Cover::new(uid(*of))
    });
    let info = TextInfo {
        id,
        from: Moment(id),
        to: Moment(id),
        covers: covers.collect(),
        replaces: Vec::new(),
    };
    Item::new(info, len)
}

fn chosen(items: &[Item]) -> Vec<u64> {
    let chosen = choose(items).unwrap_or_default();
    chosen.iter().map(|item| item.info.id).collect()
}

const KB: u64 = 1 << 10;
const MB: u64 = 1 << 20;

#[test]
fn small_files_soon_and_large_ones_rarely() {
    let small = |count: u64| -> Vec<Item> {
        (0..count)
            .map(|id| file(id, 20 * KB, &[(1, id as u32, id as u32)]))
            .collect()
    };
    assert!(chosen(&small(15)).is_empty());
    assert_eq!(chosen(&small(16)), (0..16).collect::<Vec<u64>>());
    // Files of another size do not count, and large ones are done.
    let mut files = small(15);
    files.push(file(15, 2 * MB, &[(2, 0, 0)]));
    files.extend((16..40).map(|id| file(id, 30 * MB, &[(3, id as u32, id as u32)])));
    assert!(chosen(&files).is_empty());
    // Many bytes are worth it, too, and never more than fit into one file.
    let files: Vec<Item> = (0..5)
        .map(|id| file(id, 11 * MB, &[(4, id as u32, id as u32)]))
        .collect();
    let found = chosen(&files);
    assert_eq!(found, [0, 1, 2, 3]);
    assert!(found.len() as u64 * 11 * MB <= MOST);
}

/// A file with text between that of two others goes with them, whatever its size,
/// or the text would be found out of its order.
#[test]
fn text_stays_in_its_order() {
    let mut files: Vec<Item> = (0..16)
        .map(|id| {
            let at = if id < 4 { id as u32 } else { id as u32 + 1 };
            file(id, KB, &[(1, at, at)])
        })
        .collect();
    files.push(file(99, 2 * MB, &[(1, 4, 4), (2, 0, 3)]));
    let wanted: Vec<u64> = (0..4).chain([99]).chain(4..16).collect();
    assert_eq!(chosen(&files), wanted);
    // One that ends later comes first, when its text is the older one.
    let files = vec![
        file(1, KB, &[(1, 6, 6)]),
        file(2, KB, &[(1, 5, 5), (2, 0, 0)]),
        file(3, KB, &[(2, 1, 1)]),
    ];
    let order: Vec<u64> = some(in_order(files))
        .iter()
        .map(|item| item.info.id)
        .collect();
    assert_eq!(order, [2, 1, 3]);
    // These two have none.
    let files = vec![
        file(1, KB, &[(1, 1, 1), (2, 2, 2)]),
        file(2, KB, &[(1, 2, 2), (2, 1, 1)]),
    ];
    assert!(in_order(files).is_none());
}

#[test]
fn covers_join() {
    let files = [
        file(1, KB, &[(1, 0, 2), (2, 7, 7)]),
        file(2, KB, &[(1, 3, 5)]),
    ];
    let covers = super::covers(&files);
    let found: Vec<_> = covers
        .iter()
        .map(|cover| (cover.uid, cover.segments, cover.until))
        .collect();
    assert_eq!(
        found,
        [
            (uid(1), Some((0, 5)), Some(Moment(5))),
            (uid(2), Some((7, 7)), Some(Moment(7))),
        ]
    );
}
