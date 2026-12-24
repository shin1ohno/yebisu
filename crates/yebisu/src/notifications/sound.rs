//! One worker, one waiting sound, built-in assets only; never a remote path.
//! Model: herdr-gpui 398c132a sound/playback.rs; assets documented in NOTICE.
use super::{Failure, Sound};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
};
struct Job {
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    sound: Sound,
    /// The player's gain, from the Volume setting.
    gain: f32,
    epoch: u64,
}
/// Plays one sound to its end, or until the predicate says it is not wanted.
type Play = Box<dyn FnMut(Sound, f32, &dyn Fn() -> bool) -> Result<(), Failure> + Send>;
pub(crate) struct Service {
    sender: SyncSender<Job>,
    epoch: Arc<AtomicU64>,
    results: Receiver<Result<(), Failure>>,
}
impl Service {
    pub fn start() -> Result<Self, Failure> {
        Self::with_player(Box::new(play))
    }
    /// The same worker with `player` in place of the audio output.
    pub(super) fn with_player(mut player: Play) -> Result<Self, Failure> {
        let (sender, jobs) = mpsc::sync_channel::<Job>(1);
        let (results, receiver) = mpsc::sync_channel(1);
        let epoch = Arc::new(AtomicU64::new(0));
        let worker_epoch = epoch.clone();
        std::thread::Builder::new()
            .name("yebisu-notification-sound".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    let wanted =
                        || worker_epoch.load(Ordering::Acquire) == job.epoch && (job.current)();
                    let result = if wanted() {
                        player(job.sound, job.gain, &wanted)
                    } else {
                        Err(Failure::Stale)
                    };
                    let _ = results.try_send(result);
                }
            })
            .map_err(|_| Failure::Native)?;
        Ok(Self {
            sender,
            epoch,
            results: receiver,
        })
    }
    pub fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }
    pub fn submit(
        &self,
        sound: Sound,
        volume: u8,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<(), Failure> {
        if volume == 0 {
            return Err(Failure::Muted);
        }
        let volume = f32::from(volume.min(100)) / 100.;
        self.sender
            .try_send(Job {
                current,
                sound,
                gain: volume * volume,
                epoch: self.epoch.load(Ordering::Acquire),
            })
            .map_err(|_| Failure::Busy)
    }
    pub fn result(&self) -> Option<Result<(), Failure>> {
        self.results.try_recv().ok()
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.cancel();
    }
}
#[cfg(target_os = "ios")]
fn play(sound: Sound, gain: f32, wanted: &dyn Fn() -> bool) -> Result<(), Failure> {
    use rodio::{Decoder, DeviceSinkBuilder, Player, Source};
    use std::{
        io::Cursor,
        time::{Duration, Instant},
    };
    let bytes: &'static [u8] = match sound {
        Sound::Done => include_bytes!("../../../../assets/sounds/done.mp3"),
        Sound::Request => include_bytes!("../../../../assets/sounds/request.mp3"),
    };
    let decoder = Decoder::try_from(Cursor::new(bytes)).map_err(|_| Failure::Native)?;
    let (error_sender, errors) = mpsc::sync_channel(1);
    let output = DeviceSinkBuilder::from_default_device()
        .map_err(|_| Failure::Native)?
        .with_error_callback(move |_| {
            let _ = error_sender.try_send(());
        })
        .open_sink_or_fallback()
        .map_err(|_| Failure::Native)?;
    let player = Player::connect_new(output.mixer());
    player.set_volume(gain);
    if !wanted() {
        return Err(Failure::Stale);
    }
    player.append(decoder.take_duration(Duration::from_secs(15)));
    let start = Instant::now();
    let result = loop {
        if !wanted() {
            break Err(Failure::Stale);
        }
        if errors.try_recv().is_ok() || start.elapsed() > Duration::from_secs(15) {
            break Err(Failure::Native);
        }
        if player.empty() {
            break Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    player.stop();
    result
}
#[cfg(not(target_os = "ios"))]
fn play(_: Sound, _: f32, _: &dyn Fn() -> bool) -> Result<(), Failure> {
    // Host models must never pretend to emit native audio.
    Err(Failure::Native)
}
