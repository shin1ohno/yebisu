use super::{Values, key_rows, store};
use crate::Result;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};
use yebisu_parity::key_rows::KeyRows;

pub(super) enum Request {
    Save {
        revision: u64,
        values: Box<Values>,
    },
    SaveKeyRows {
        revision: u64,
        rows: Arc<KeyRows>,
        /// The file there could not be read (`key_rows::save`).
        replaces: bool,
    },
    #[cfg(test)]
    Barrier(mpsc::SyncSender<()>),
    #[cfg(all(test, not(target_os = "ios")))]
    Pause(mpsc::SyncSender<()>, mpsc::Receiver<()>),
}
pub(super) enum Completion {
    Loaded(Result<Values>),
    Saved(u64, Result<()>),
    KeyRowsLoaded(Result<Arc<KeyRows>>),
    KeyRowsSaved(u64, Result<()>),
}
pub(super) fn start(
    root: PathBuf,
) -> Result<(mpsc::SyncSender<Request>, mpsc::Receiver<Completion>)> {
    let (send, receive) = mpsc::sync_channel::<Request>(1);
    let (done, replies) = mpsc::sync_channel(2);
    thread::Builder::new()
        .name("settings-store".into())
        .spawn(move || {
            if done.send(Completion::Loaded(store::load(&root))).is_err()
                || done
                    .send(Completion::KeyRowsLoaded(
                        key_rows::load(&root).map(Arc::new),
                    ))
                    .is_err()
            {
                return;
            }
            while let Ok(request) = receive.recv() {
                let completion = match request {
                    Request::Save { revision, values } => {
                        Completion::Saved(revision, store::save(&root, &values))
                    }
                    Request::SaveKeyRows {
                        revision,
                        rows,
                        replaces,
                    } => Completion::KeyRowsSaved(revision, key_rows::save(&root, &rows, replaces)),
                    #[cfg(test)]
                    Request::Barrier(ack) => {
                        let _ = ack.send(());
                        continue;
                    }
                    #[cfg(all(test, not(target_os = "ios")))]
                    Request::Pause(entered, resume) => {
                        let _ = entered.send(());
                        let _ = resume.recv();
                        continue;
                    }
                };
                if done.send(completion).is_err() {
                    break;
                }
            }
        })?;
    Ok((send, replies))
}
