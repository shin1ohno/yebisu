use crate::{
    Error,
    store::{
        Cover, Disk, lock,
        support::{Bench, ok, uid},
    },
};
use std::{
    fs::File,
    io,
    sync::{Arc, Mutex, mpsc},
};
use yebisu_recall::model::Moment;

/// A year's index file takes minutes, and nobody who records may wait for it.
#[test]
fn storing_an_index_file_does_not_hold_the_list() {
    struct Slow {
        started: Mutex<mpsc::Sender<()>>,
        goes_on: Mutex<mpsc::Receiver<()>>,
    }
    impl Disk for Slow {
        fn sync(&self, file: &File) -> io::Result<()> {
            if file.metadata()?.len() > 1 << 20 {
                let _ = lock(&self.started).send(());
                let _ = lock(&self.goes_on).recv();
            }
            Ok(())
        }
    }
    let bench = Bench::new();
    let (started, has_started) = mpsc::channel();
    let (go_on, goes_on) = mpsc::channel();
    let disk = Slow {
        started: Mutex::new(started),
        goes_on: Mutex::new(goes_on),
    };
    let store = bench.stopped_on(Arc::new(disk));
    std::thread::scope(|scope| {
        let put = scope.spawn(|| {
            let span = (Moment(1), Moment(2));
            let content = vec![7; 2 << 20];
            store.texts().put(span, Vec::new(), &content, Vec::new())
        });
        ok(has_started.recv());
        let is_free = store.cx.catalog.try_lock().is_ok();
        ok(go_on.send(()));
        assert!(put.join().is_ok_and(|put| put.is_ok()));
        assert!(is_free);
    });
}

/// While files were merged one of them was written anew, without something that is
/// void now. The merged one still has it, so it may not take their place.
#[test]
fn a_file_that_replaces_what_went_is_not_stored() {
    let bench = Bench::new();
    let store = bench.store();
    let span = (Moment(1), Moment(2));
    let put = |content: &[u8], replaces: Vec<u64>| {
        let cover = Cover::new(uid(1));
        store.texts().put(span, vec![cover], content, replaces)
    };
    let one = ok(put(b"one", Vec::new()));
    let two = ok(put(b"two", Vec::new()));
    let anew = ok(put(b"anew", vec![two]));
    assert!(matches!(
        put(b"onetwo", vec![one, two]),
        Err(Error::NotKept)
    ));
    let left = ok(store.texts().list()).into_iter().map(|info| info.id);
    assert_eq!(left.collect::<Vec<_>>(), [one, anew]);
    drop(store);
    assert_eq!(bench.problems(), [""; 0]);
}
