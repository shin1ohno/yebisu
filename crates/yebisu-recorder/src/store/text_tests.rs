use crate::store::{
    Disk, lock,
    support::{Bench, ok},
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
