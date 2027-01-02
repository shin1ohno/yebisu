use super::*;
use crate::terminal_painter::ReadyImage;

fn picture(side: u32) -> Outcome {
    let pixels = image::RgbaImage::new(side, side);
    Ok(Arc::new(Picture {
        image: ReadyImage::new(pixels, (side, side)),
        _held: Default::default(),
    }))
}

fn image(key: u64, side: u32) -> Image {
    Image {
        key,
        id: u32::try_from(key).unwrap_or(0),
        number: 0,
        size: (side, side),
        ready: None,
        job: Some(key),
        older: None,
        previous: None,
        used: key,
    }
}

fn placement(key: u64, image: u64) -> Placement {
    Placement {
        key,
        image,
        id: 0,
        anchors: vec![Anchor {
            mark: u32::try_from(key).unwrap_or(0),
            right: 0,
        }],
        cells: (1, 1),
        extent: (1., 1.),
        offset: (0., 0.),
        source: [0, 0, 1, 1],
        z: 0,
        holders: false,
        used: key,
    }
}

fn insert(store: &mut Store, image: Image) {
    if let Err(error) = store.insert(image) {
        panic!("insert: {error}");
    }
}

#[test]
fn f39_the_image_longest_unused_goes_first_and_those_not_placed_before_others() {
    let mut store = Store::default();
    // Each takes 16 MiB: six fit.
    for key in 1..=6 {
        insert(&mut store, image(key, 2048));
    }
    store.place(placement(1, 1));
    store.place(placement(2, 2));
    store.images[0].used = 9;
    for key in 7..=11 {
        insert(&mut store, image(key, 2048));
    }
    let keys = |store: &Store| store.images.iter().map(|i| i.key).collect::<Vec<_>>();
    assert_eq!(keys(&store), [1, 2, 8, 9, 10, 11]);
    assert_eq!(store.placements.len(), 2);
    // Placed ones go when there is no other, with their placements.
    for key in 8..=11 {
        store.place(placement(key, key));
    }
    insert(&mut store, image(12, 2048));
    assert_eq!(keys(&store), [1, 8, 9, 10, 11, 12]);
    assert!(store.placements.iter().all(|p| p.image != 2));
    assert!(store.bytes() <= MAX_TERMINAL_BYTES);
}

#[test]
fn f39_images_and_placements_are_bounded_in_number() {
    let mut store = Store::default();
    for key in 1..=2 * MAX_IMAGES as u64 {
        insert(&mut store, image(key, 1));
    }
    assert_eq!(store.images.len(), MAX_IMAGES);
    let newest = 2 * MAX_IMAGES as u64;
    for key in 1..=2 * MAX_PLACEMENTS as u64 {
        store.place(placement(key, newest));
    }
    assert_eq!(store.placements.len(), MAX_PLACEMENTS);
    assert_eq!(store.placements[0].key, MAX_PLACEMENTS as u64 + 1);
    // One of the same id moves instead.
    for key in 1..=3 {
        store.place(Placement {
            id: 7,
            ..placement(key, newest)
        });
    }
    let same = store.placements.iter().filter(|p| p.id == 7).count();
    assert_eq!(same, 1);
}

#[test]
fn f39_a_finished_image_is_taken_only_by_the_one_that_waits_for_it() {
    let mut store = Store::default();
    insert(&mut store, image(1, 1));
    assert!(!store.finish(5, &picture(1)));
    assert!(store.finish(1, &picture(1)));
    assert!(store.images[0].ready.is_some());
    insert(&mut store, image(2, 1));
    assert!(store.finish(2, &Err(Refusal::BadPng)));
    assert_eq!(store.images.len(), 1);
}

#[test]
fn f39_all_terminals_together_have_one_bound() {
    use super::super::{Held, MAX_TOTAL_BYTES, over};
    let mut held = Held::default();
    assert!(held.grow(1000));
    assert!(!held.grow(MAX_TOTAL_BYTES), "more than there is");
    // Nothing of the refused part is counted, nor given back later.
    assert_eq!(held.0, 1000);
    assert!(held.grow(1000));
    assert!(over(MAX_TOTAL_BYTES, 0) >= 2000);
    assert_eq!(over(0, 0), 0);
}
