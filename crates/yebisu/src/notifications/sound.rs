//! One worker, one waiting sound: yebisu's own, or a file that a remote window's
//! host sent (docs/remote-scene.md). Never a path of a host.
//! Model: herdr-gpui 398c132a sound/playback.rs; assets documented in NOTICE.
use super::{Failure, Sound, wave};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
};
/// What is played.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Source {
    BuiltIn(Sound),
    /// A file of a host, untrusted. What is no WAV or MP3 is the sound for
    /// "done" instead.
    File(Arc<[u8]>),
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BuiltIn(sound) => f.debug_tuple("BuiltIn").field(sound).finish(),
            Self::File(bytes) => write!(f, "File({} bytes)", bytes.len()),
        }
    }
}

struct Job {
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    sound: Source,
    volume: u8,
    epoch: u64,
}
pub(crate) struct Service {
    sender: SyncSender<Job>,
    epoch: Arc<AtomicU64>,
    results: Receiver<Result<(), Failure>>,
    worker: std::thread::JoinHandle<()>,
}
impl Service {
    pub fn start() -> Result<Self, Failure> {
        let (sender, jobs) = mpsc::sync_channel::<Job>(1);
        let (results, receiver) = mpsc::sync_channel(1);
        let epoch = Arc::new(AtomicU64::new(0));
        let worker_epoch = epoch.clone();
        let worker = std::thread::Builder::new()
            .name("yebisu-notification-sound".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    if worker_epoch.load(Ordering::Acquire) != job.epoch || !(job.current)() {
                        let _ = results.try_send(Err(Failure::Stale));
                        continue;
                    }
                    let result = play(&job, &worker_epoch);
                    let _ = results.try_send(result);
                }
            })
            .map_err(|_| Failure::Native)?;
        Ok(Self {
            sender,
            epoch,
            results: receiver,
            worker,
        })
    }
    /// The worker has ended: a file of a host may have been too much for a decoder.
    pub fn is_over(&self) -> bool {
        self.worker.is_finished()
    }
    pub fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }
    pub fn submit(
        &self,
        sound: Source,
        volume: u8,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<(), Failure> {
        if volume == 0 {
            return Err(Failure::Muted);
        }
        self.sender
            .try_send(Job {
                current,
                sound,
                volume: volume.min(100),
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
type Samples = Box<dyn rodio::Source + Send>;

#[cfg(target_os = "ios")]
fn built_in(sound: Sound) -> Result<Samples, Failure> {
    let bytes: &'static [u8] = match sound {
        Sound::Done => include_bytes!("../../../../assets/sounds/done.mp3"),
        Sound::Request => include_bytes!("../../../../assets/sounds/request.mp3"),
    };
    let decoder = rodio::Decoder::try_from(std::io::Cursor::new(bytes));
    Ok(Box::new(decoder.map_err(|_| Failure::Native)?))
}

#[cfg(target_os = "ios")]
fn open(source: &Source) -> Result<Samples, Failure> {
    let bytes = match source {
        Source::BuiltIn(sound) => return built_in(*sound),
        Source::File(bytes) => bytes,
    };
    if let Some(file) = wave::read(bytes)
        && let (Some(channels), Some(rate)) = (
            std::num::NonZeroU16::new(file.channels),
            std::num::NonZeroU32::new(file.rate),
        )
    {
        let samples = rodio::buffer::SamplesBuffer::new(channels, rate, file.samples);
        return Ok(Box::new(samples));
    }
    match rodio::Decoder::try_from(std::io::Cursor::new(bytes.to_vec())) {
        Ok(decoder) => Ok(Box::new(decoder)),
        Err(_) => built_in(Sound::Done),
    }
}

/// The switch for silent mode counts, and music of other apps goes on.
#[cfg(target_os = "ios")]
#[allow(
    unsafe_code,
    reason = "AVAudioSession's shared instance and a constant of AVFAudio"
)]
fn be_quiet_in_silent_mode() {
    use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryAmbient};
    // SAFETY: the shared session may be used from any thread, and the constant is
    // there on every system that yebisu runs on.
    let set = unsafe {
        AVAudioSessionCategoryAmbient
            .map(|ambient| AVAudioSession::sharedInstance().setCategory_error(ambient))
    };
    if !matches!(set, Some(Ok(()))) {
        tracing::debug!("the audio session keeps its category");
    }
}

#[cfg(target_os = "ios")]
fn play(job: &Job, epoch: &AtomicU64) -> Result<(), Failure> {
    use rodio::{DeviceSinkBuilder, Player, Source as _};
    use std::time::{Duration, Instant};
    let sound = open(&job.sound)?;
    be_quiet_in_silent_mode();
    let (error_sender, errors) = mpsc::sync_channel(1);
    let output = DeviceSinkBuilder::from_default_device()
        .map_err(|_| Failure::Native)?
        .with_error_callback(move |_| {
            let _ = error_sender.try_send(());
        })
        .open_sink_or_fallback()
        .map_err(|_| Failure::Native)?;
    let player = Player::connect_new(output.mixer());
    let volume = f32::from(job.volume) / 100.;
    player.set_volume(volume * volume);
    if epoch.load(Ordering::Acquire) != job.epoch || !(job.current)() {
        return Err(Failure::Stale);
    }
    player.append(sound.take_duration(Duration::from_secs(wave::MAX_SECONDS as u64)));
    let start = Instant::now();
    let result = loop {
        if epoch.load(Ordering::Acquire) != job.epoch || !(job.current)() {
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
fn play(job: &Job, _epoch: &AtomicU64) -> Result<(), Failure> {
    let _ = (&job.sound, job.volume, wave::read);
    // Host models must never pretend to emit native audio.
    Err(Failure::Native)
}
