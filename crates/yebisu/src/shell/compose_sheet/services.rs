//! Apple's photo picker and recognizer behind two small traits. The iPad app
//! runs `yebisu-native`; the host tests put their own in place.
use gpui::Window;
use yebisu_parity::compose::{AttachFailure, DictateFailure};

/// What the photo picker says: `Closed` first, then one event for each photo.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Closed {
        photos: usize,
    },
    Loaded {
        index: usize,
        bytes: Vec<u8>,
    },
    Failed {
        index: usize,
        failure: AttachFailure,
    },
}

/// The number of one picker. The photos of an older one can still load, for
/// example from iCloud, while a newer one is up.
pub(crate) type PickerId = u64;

pub(crate) trait PhotoPicker {
    /// Shows a picker over `window`; an error is a text for the person.
    fn present(
        &mut self,
        window: &Window,
        screenshots: bool,
        photos: usize,
    ) -> Result<PickerId, &'static str>;
    fn next_event(&mut self) -> Option<(PickerId, Picked)>;
    /// Takes a picker away and stops what still loads.
    fn close(&mut self, picker: PickerId);
}

/// What was heard, in order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// The words of the utterance so far; `end` says that it is over.
    Words {
        text: String,
        end: bool,
    },
    Done,
    Failed(DictateFailure),
}

pub(crate) trait Speech {
    fn start(&mut self) -> Result<(), DictateFailure>;
    fn heard(&mut self) -> Vec<Heard>;
    /// Turns the microphone off; the last words still come.
    fn stop(&mut self);
    /// Turns the microphone off; nothing more comes.
    fn cancel(&mut self);
}

pub(crate) struct Services {
    pub(crate) photos: Box<dyn PhotoPicker>,
    pub(crate) speech: Box<dyn Speech>,
}

impl Default for Services {
    #[cfg(target_os = "ios")]
    fn default() -> Self {
        Self {
            photos: Box::<native::Photos>::default(),
            speech: Box::<native::Microphone>::default(),
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn default() -> Self {
        Self {
            photos: Box::new(Missing),
            speech: Box::new(Missing),
        }
    }
}

/// A computer without the services.
#[cfg(not(target_os = "ios"))]
struct Missing;

#[cfg(not(target_os = "ios"))]
impl PhotoPicker for Missing {
    fn present(&mut self, _: &Window, _: bool, _: usize) -> Result<PickerId, &'static str> {
        Err("There is no photo library here.")
    }
    fn next_event(&mut self) -> Option<(PickerId, Picked)> {
        None
    }
    fn close(&mut self, _: PickerId) {}
}

#[cfg(not(target_os = "ios"))]
impl Speech for Missing {
    fn start(&mut self) -> Result<(), DictateFailure> {
        Err(DictateFailure::Unavailable)
    }
    fn heard(&mut self) -> Vec<Heard> {
        Vec::new()
    }
    fn stop(&mut self) {}
    fn cancel(&mut self) {}
}

#[cfg(target_os = "ios")]
mod native {
    use super::*;
    use crate::handoff::IMAGE_LIMIT;
    use yebisu_native::{
        Error,
        photos::{self, PhotoFailure, PickEvent, Picker},
        speech::{self, Dictation, SpeechFailure},
    };
    use yebisu_parity::compose::choose_locale;

    #[derive(Default)]
    pub(super) struct Photos {
        /// Each is there until all its photos came: at most one photo for
        /// each place in the drafts.
        pickers: Vec<(PickerId, Picker)>,
        last: PickerId,
    }

    impl PhotoPicker for Photos {
        fn present(
            &mut self,
            window: &Window,
            screenshots: bool,
            photos: usize,
        ) -> Result<PickerId, &'static str> {
            let picker = photos::present(window, screenshots, photos, IMAGE_LIMIT);
            let picker = picker.map_err(|error| match error {
                Error::Busy => "Close the other panel first.",
                Error::NoWindow | Error::Thread => "The photo library did not open.",
            })?;
            self.last += 1;
            self.pickers.push((self.last, picker));
            Ok(self.last)
        }

        fn next_event(&mut self) -> Option<(PickerId, Picked)> {
            let (id, event) = self
                .pickers
                .iter()
                .find_map(|(id, picker)| Some((*id, picker.next_event()?)))?;
            let event = match event {
                PickEvent::Closed { count } => Picked::Closed { photos: count },
                PickEvent::Loaded { index, bytes } => Picked::Loaded { index, bytes },
                PickEvent::Failed { index, reason } => Picked::Failed {
                    index,
                    failure: match reason {
                        PhotoFailure::Unreadable => AttachFailure::Unreadable,
                        PhotoFailure::Unsupported => AttachFailure::Unsupported,
                        PhotoFailure::TooLarge => AttachFailure::TooLarge,
                    },
                },
            };
            Some((id, event))
        }

        fn close(&mut self, picker: PickerId) {
            self.pickers.retain(|(id, _)| *id != picker);
        }
    }

    #[derive(Default)]
    pub(super) struct Microphone(Option<Dictation>);

    impl Speech for Microphone {
        fn start(&mut self) -> Result<(), DictateFailure> {
            self.0 = None;
            let dictation =
                speech::start(|preferred, supported| choose_locale(preferred, supported, None));
            self.0 = Some(dictation.map_err(|_| DictateFailure::Unavailable)?);
            Ok(())
        }

        fn heard(&mut self) -> Vec<Heard> {
            let Some(dictation) = &self.0 else {
                return Vec::new();
            };
            dictation
                .heard()
                .into_iter()
                .map(|heard| match heard {
                    speech::Heard::Words { text, end } => Heard::Words { text, end },
                    speech::Heard::Done => Heard::Done,
                    speech::Heard::Failed(failure) => Heard::Failed(match failure {
                        SpeechFailure::Denied => DictateFailure::Denied,
                        SpeechFailure::Unavailable => DictateFailure::Unavailable,
                        SpeechFailure::Language => DictateFailure::Language,
                        SpeechFailure::Interrupted => DictateFailure::Interrupted,
                        SpeechFailure::Failed => DictateFailure::Failed,
                    }),
                })
                .collect()
        }

        fn stop(&mut self) {
            if let Some(dictation) = &self.0 {
                dictation.stop();
            }
        }

        fn cancel(&mut self) {
            self.0 = None;
        }
    }
}
