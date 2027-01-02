//! The store for what painting needs.

use std::cell::Cell;

use yebisu_scene_client::Textures;

#[test]
fn it_makes_a_texture_once() {
    let mut store = Textures::new(100);
    let made = Cell::new(0);
    let make = || made.replace(made.get() + 1);
    for _ in 0..3 {
        store.next_picture();
        assert_eq!(store.get_or_make((1, 7), 10, make), Some(&0));
        // The same tile of another epoch is another picture.
        assert_eq!(store.get_or_make((2, 7), 10, make), Some(&1));
    }
    assert_eq!((made.get(), store.bytes(), store.len()), (2, 20, 2));
}

#[test]
fn the_longest_unused_go_first() {
    let mut store = Textures::new(100);
    for key in 0..10 {
        store.next_picture();
        assert!(store.get_or_make(key, 10, || key).is_some());
    }
    store.next_picture();
    assert!(store.get_or_make(0, 10, || 0).is_some());
    assert!(store.get_or_make(10, 10, || 10).is_some());
    let mut gone = store.take_evicted();
    gone.sort_unstable();
    // Room for the new one and a quarter to spare; 0 was used just now.
    assert_eq!(gone, [1, 2, 3, 4]);
    assert_eq!(store.bytes(), 70);
    assert!(store.take_evicted().is_empty());
}

#[test]
fn one_picture_cannot_take_more_than_the_budget() {
    // One mask in more colours than there is memory for.
    let mut store = Textures::new(64 << 20);
    let made = Cell::new(0);
    for picture in 0..3 {
        store.next_picture();
        let mut painted = 0;
        for color in 0..100_000 {
            let make = || made.set(made.get() + 1);
            let texture = store.get_or_make((picture, color), 1 << 20, make);
            painted += usize::from(texture.is_some());
            assert!(store.bytes() <= 64 << 20);
        }
        assert_eq!(painted, 64);
        assert_eq!(
            store.take_evicted().len(),
            if picture == 0 { 0 } else { 64 }
        );
    }
    assert_eq!(made.get(), 3 * 64, "nothing is made to be thrown away");
    assert_eq!(store.get_or_make((9, 9), usize::MAX, || ()), None);
}

#[test]
fn what_is_on_the_screen_stays() {
    let mut store = Textures::new(100);
    store.next_picture();
    for key in 0..5 {
        assert!(store.get_or_make(key, 10, || key).is_some());
    }
    store.next_picture();
    for key in 0..5 {
        assert!(store.get_or_make(key, 10, || 99).is_some());
    }
    // Too large together with the five in use, although it would fit alone.
    assert_eq!(store.get_or_make(5, 60, || 5), None);
    assert!(store.take_evicted().is_empty());
    assert_eq!(store.get_or_make(6, 50, || 6), Some(&6));
    store.next_picture();
    assert_eq!(store.get_or_make(5, 60, || 5), Some(&5));
}

#[test]
fn an_old_epoch_goes_at_once() {
    let mut store = Textures::new(100);
    for key in [(1, 1), (1, 2), (2, 1)] {
        assert!(store.get_or_make(key, 10, || key).is_some());
    }
    store.retain(|(epoch, _)| *epoch == 2);
    let mut gone = store.take_evicted();
    gone.sort_unstable();
    assert_eq!(gone, [(1, 1), (1, 2)]);
    assert_eq!((store.len(), store.bytes()), (1, 10));
    assert!(!store.is_empty());
}
