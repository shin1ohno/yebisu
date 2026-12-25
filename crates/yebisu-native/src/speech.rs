//! Dictation with Apple's recognizer, for a button in the app: iPadOS has no
//! call that starts the dictation of its own keyboard.
//!
//! One thread owns every audio object. The recognizer and the audio tap call
//! back on their own queues and only fill the mailbox that the app reads.
#![allow(
    unsafe_code,
    reason = "Speech and AVFAudio calls, and blocks that they run on their queues"
)]
use crate::{
    Error, Result,
    bindings::{RecognitionRequest, RecognitionResult, RecognitionTask, Recognizer},
};
use block2::RcBlock;
use objc2::{AnyThread, rc::Retained, runtime::Bool};
use objc2_avf_audio::{
    AVAudioApplication, AVAudioEngine, AVAudioInputNode, AVAudioPCMBuffer, AVAudioSession,
    AVAudioSessionCategory, AVAudioSessionCategoryOptions, AVAudioSessionCategoryPlayAndRecord,
    AVAudioSessionMode, AVAudioTime,
};
use objc2_foundation::{NSError, NSInteger, NSLocale, NSOperationQueue, NSString};
use std::{
    collections::VecDeque,
    ptr::NonNull,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};

/// How often the thread looks at the engine and at the clock.
const TICK: Duration = Duration::from_millis(100);
/// A forgotten microphone turns itself off.
const LONGEST: Duration = Duration::from_secs(300);
/// How long the last words can take after Stop.
const LAST_WORDS: Duration = Duration::from_secs(3);
/// The permission questions stay on the screen until the person answers.
const QUESTION: Duration = Duration::from_secs(120);
/// The ended utterances that wait for the app; more are joined to the last.
const UTTERANCES: usize = 64;
const TAP_FRAMES: u32 = 1024;

/// One dictation at a time uses the microphone and the app's audio session.
static TURN: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechFailure {
    /// The person did not allow the microphone or speech recognition.
    Denied,
    /// There is no microphone or no recognizer now.
    Unavailable,
    /// No recognizer knows the person's languages.
    Language,
    /// A call, another app or a changed microphone stopped it.
    Interrupted,
    /// The recognizer reported an error.
    Failed,
}

/// What was heard, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The words of the utterance so far; `end` says that it is over.
    Words { text: String, end: bool },
    /// Nothing more comes.
    Done,
    /// It stopped by itself; what came before counts.
    Failed(SpeechFailure),
}

#[derive(Default)]
struct Mailbox {
    ended: VecDeque<String>,
    /// Only the newest words of the open utterance count.
    live: Option<String>,
    last: Option<Heard>,
    closed: bool,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Mailbox>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Mailbox> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn words(&self, text: String, end: bool) {
        let mut mailbox = self.lock();
        if mailbox.closed {
            return;
        }
        if !end {
            mailbox.live = Some(text);
            return;
        }
        mailbox.live = None;
        if mailbox.ended.len() < UTTERANCES {
            mailbox.ended.push_back(text);
        } else if let Some(last) = mailbox.ended.back_mut() {
            last.push(' ');
            last.push_str(&text);
        }
    }

    fn close(&self, last: Heard) {
        let mut mailbox = self.lock();
        if !mailbox.closed {
            mailbox.closed = true;
            mailbox.last = Some(last);
        }
    }

    fn closed(&self) -> bool {
        self.lock().closed
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Stop,
    Cancel,
}

/// A running dictation. Dropping it turns the microphone off.
pub struct Dictation {
    orders: SyncSender<Order>,
    shared: Shared,
}

impl Dictation {
    /// Everything that was heard since the last call.
    pub fn heard(&self) -> Vec<Heard> {
        let mut mailbox = self.shared.lock();
        let mut heard: Vec<Heard> = mailbox
            .ended
            .drain(..)
            .map(|text| Heard::Words { text, end: true })
            .collect();
        heard.extend(
            mailbox
                .live
                .take()
                .map(|text| Heard::Words { text, end: false }),
        );
        heard.extend(mailbox.last.take());
        heard
    }

    /// Turns the microphone off and waits for the last words.
    pub fn stop(&self) {
        let _ = self.orders.try_send(Order::Stop);
    }
}

impl Drop for Dictation {
    fn drop(&mut self) {
        // A full channel already holds an order, and the closed one ends the
        // thread too.
        let _ = self.orders.try_send(Order::Cancel);
        self.shared.lock().closed = true;
    }
}

/// Starts to listen. `choose` gets the person's languages and those of the
/// recognizer, and answers one of the latter. It runs on the new thread, as
/// everything else does: this call does not block.
pub fn start(
    choose: impl FnOnce(&[String], &[String]) -> Option<String> + Send + 'static,
) -> Result<Dictation> {
    // Two orders fit: Stop, and Cancel after it.
    let (orders, receive) = sync_channel(2);
    let shared = Shared::default();
    let told = shared.clone();
    std::thread::Builder::new()
        .name("yebisu-dictation".into())
        .spawn(move || {
            let last = match listen(&receive, &told, choose) {
                Ok(()) => Heard::Done,
                Err(failure) => Heard::Failed(failure),
            };
            told.close(last);
        })
        .map_err(|_| Error::Thread)?;
    Ok(Dictation { orders, shared })
}

fn listen(
    orders: &Receiver<Order>,
    shared: &Shared,
    choose: impl FnOnce(&[String], &[String]) -> Option<String>,
) -> std::result::Result<(), SpeechFailure> {
    if !allowed(orders, ask_speech)? || !allowed(orders, ask_microphone)? {
        return Err(SpeechFailure::Denied);
    }
    let supported: Vec<String> = Recognizer::supportedLocales()
        .iter()
        .map(|locale| locale.localeIdentifier().to_string())
        .collect();
    let preferred: Vec<String> = NSLocale::preferredLanguages()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let locale = choose(&preferred, &supported).ok_or(SpeechFailure::Language)?;
    let locale =
        NSLocale::initWithLocaleIdentifier(NSLocale::alloc(), &NSString::from_str(&locale));
    let recognizer =
        Recognizer::initWithLocale(Recognizer::alloc(), &locale).ok_or(SpeechFailure::Language)?;
    if !recognizer.isAvailable() {
        return Err(SpeechFailure::Unavailable);
    }
    // Results never wait for the main thread.
    let queue = NSOperationQueue::new();
    recognizer.setQueue(&queue);
    let request = RecognitionRequest::new();
    request.setShouldReportPartialResults(true);
    request.setAddsPunctuation(true);
    request.setRequiresOnDeviceRecognition(recognizer.supportsOnDeviceRecognition());

    // The dictation before this one can still turn its microphone off. It puts
    // the app's sounds back first, or it would undo what follows here.
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    if shared.closed() {
        return Ok(());
    }
    let _session = Session::record()?;
    let microphone = Microphone::open(&request)?;
    let heard = shared.clone();
    let (finished, end) = sync_channel(1);
    let results = RcBlock::new(move |result: *mut RecognitionResult, error: *mut NSError| {
        // SAFETY: Speech passes nil or an object that lives for this call.
        let (result, failed) = unsafe { (result.as_ref(), !error.is_null()) };
        if let Some(result) = result {
            let text = result.bestTranscription().formattedString().to_string();
            let last = result.isFinal();
            heard.words(text, last || result.speechRecognitionMetadata().is_some());
            if last {
                let _ = finished.try_send(Ok(()));
            }
        }
        if failed {
            let _ = finished.try_send(Err(SpeechFailure::Failed));
        }
    });
    // SAFETY: the block runs on `queue`. What it holds is Send.
    let task = Task(unsafe { recognizer.recognitionTask(&request, &results) });
    microphone.start()?;

    let started = Instant::now();
    let order = loop {
        match orders.recv_timeout(TICK) {
            Ok(order) => break order,
            Err(RecvTimeoutError::Disconnected) => break Order::Cancel,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Ok(result) = end.try_recv() {
            return result;
        }
        if !microphone.running() {
            return Err(SpeechFailure::Interrupted);
        }
        if started.elapsed() >= LONGEST {
            break Order::Stop;
        }
    };
    drop(microphone);
    if order == Order::Cancel || shared.closed() {
        return Ok(());
    }
    // The words of the last second can still change. A cancelled dictation
    // does not wait for them.
    request.endAudio();
    let until = Instant::now() + LAST_WORDS;
    while Instant::now() < until && end.recv_timeout(TICK).is_err() {
        if !matches!(orders.try_recv(), Err(TryRecvError::Empty)) {
            break;
        }
    }
    drop(task);
    Ok(())
}

/// Asks one permission question and waits for its answer.
fn allowed(
    orders: &Receiver<Order>,
    ask: fn(SyncSender<bool>),
) -> std::result::Result<bool, SpeechFailure> {
    let (answer, receive) = sync_channel(1);
    ask(answer);
    let end = Instant::now() + QUESTION;
    loop {
        match receive.recv_timeout(TICK) {
            Ok(allowed) => return Ok(allowed),
            Err(RecvTimeoutError::Timeout) if Instant::now() < end => {}
            Err(_) => return Err(SpeechFailure::Unavailable),
        }
        if !matches!(orders.try_recv(), Err(TryRecvError::Empty)) {
            return Err(SpeechFailure::Interrupted);
        }
    }
}

fn ask_speech(answer: SyncSender<bool>) {
    let block = RcBlock::new(move |status: NSInteger| {
        let _ = answer.try_send(status == Recognizer::AUTHORIZED);
    });
    // SAFETY: scripts/ios/Info.plist has the usage text (its test checks), and
    // the block holds only a sender.
    unsafe { Recognizer::requestAuthorization(&block) };
}

fn ask_microphone(answer: SyncSender<bool>) {
    let block = RcBlock::new(move |allowed: Bool| {
        let _ = answer.try_send(allowed.as_bool());
    });
    // SAFETY: as for `ask_speech`.
    unsafe { AVAudioApplication::requestRecordPermissionWithCompletionHandler(&block) };
}

/// The recognizer's work; dropping it ends the work.
struct Task(Retained<RecognitionTask>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// The app's audio session while it records. Notification sounds use the same
/// session, so its category, mode and options come back at the end.
struct Session {
    session: Retained<AVAudioSession>,
    category: Retained<AVAudioSessionCategory>,
    mode: Retained<AVAudioSessionMode>,
    options: AVAudioSessionCategoryOptions,
}

impl Session {
    fn record() -> std::result::Result<Self, SpeechFailure> {
        // SAFETY: AVAudioSession is made for every thread.
        unsafe {
            let session = AVAudioSession::sharedInstance();
            let this = Self {
                category: session.category(),
                mode: session.mode(),
                options: session.categoryOptions(),
                session,
            };
            let record = AVAudioSessionCategoryPlayAndRecord.ok_or(SpeechFailure::Unavailable)?;
            this.session
                .setCategory_mode_options_error(
                    record,
                    &this.mode,
                    AVAudioSessionCategoryOptions::DuckOthers
                        | AVAudioSessionCategoryOptions::DefaultToSpeaker,
                )
                .and_then(|()| this.session.setActive_error(true))
                .map_err(|_| SpeechFailure::Unavailable)?;
            Ok(this)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: as in `record`. A failure leaves the sounds as they are.
        let _ = unsafe {
            self.session
                .setCategory_mode_options_error(&self.category, &self.mode, self.options)
        };
    }
}

/// The engine that sends the microphone's buffers to the recognizer.
struct Microphone {
    engine: Retained<AVAudioEngine>,
    input: Retained<AVAudioInputNode>,
}

impl Microphone {
    fn open(request: &Retained<RecognitionRequest>) -> std::result::Result<Self, SpeechFailure> {
        // SAFETY: the engine is used on this thread only. `installTapOnBus`
        // raises an exception, which ends the app, for a format without a rate
        // or channels, for a second tap, or without the permission: the format
        // is checked here, the engine is new, and `listen` asked before.
        unsafe {
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            let format = input.outputFormatForBus(0);
            if format.sampleRate() <= 0. || format.channelCount() == 0 {
                return Err(SpeechFailure::Unavailable);
            }
            let request = request.clone();
            let tap = RcBlock::new(
                move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
                    request.appendAudioPCMBuffer(buffer.as_ref());
                },
            );
            input.installTapOnBus_bufferSize_format_block(
                0,
                TAP_FRAMES,
                Some(&format),
                RcBlock::as_ptr(&tap),
            );
            Ok(Self { engine, input })
        }
    }

    fn start(&self) -> std::result::Result<(), SpeechFailure> {
        // SAFETY: as in `open`.
        unsafe {
            self.engine.prepare();
            self.engine
                .startAndReturnError()
                .map_err(|_| SpeechFailure::Unavailable)
        }
    }

    fn running(&self) -> bool {
        // SAFETY: as in `open`.
        unsafe { self.engine.isRunning() }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // SAFETY: as in `open`; the tap goes before the engine.
        unsafe {
            self.engine.stop();
            self.input.removeTapOnBus(0);
        }
    }
}
