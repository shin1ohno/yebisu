//! Apple's photo picker and recognizer behind two small traits. The iPad app
//! runs `yebisu-native`; the host tests put their own in place.
use gpui::Window;
use yebisu_parity::compose::{AttachFailure, DictateFailure, Languages, Spoken};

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
    /// The language that it listens in, before any words.
    In(Hearing),
    /// The words of the utterance so far; `end` says that it is over.
    Words {
        text: String,
        end: bool,
    },
    Done,
    Failed(DictateFailure),
}

/// A language as the person reads it, and the ones to change to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hearing {
    pub(crate) name: gpui::SharedString,
    pub(crate) languages: Languages,
}

/// The languages of the keyboards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Keyboards {
    /// The one that the focused field uses.
    pub(crate) current: Option<String>,
    pub(crate) all: Vec<String>,
}

pub(crate) trait Speech {
    fn keyboards(&self, window: &Window) -> Keyboards;
    fn start(&mut self, spoken: Spoken) -> Result<(), DictateFailure>;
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
    fn keyboards(&self, _: &Window) -> Keyboards {
        Keyboards::default()
    }
    fn start(&mut self, _: Spoken) -> Result<(), DictateFailure> {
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
    use std::sync::mpsc::{Receiver, sync_channel};
    use yebisu_native::{
        Error, keyboard,
        photos::{self, PhotoFailure, PickEvent, Picker},
        speech::{self, Dictation, SpeechFailure},
    };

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
    pub(super) struct Microphone {
        dictation: Option<Dictation>,
        /// The languages, from the thread that asks the recognizer for its.
        languages: Option<Receiver<Languages>>,
    }

    impl Speech for Microphone {
        fn keyboards(&self, window: &Window) -> Keyboards {
            // Without them the iPad's preferred languages are left.
            keyboard::keyboards(window).map_or_else(
                |_| Keyboards::default(),
                |keyboards| Keyboards {
                    current: keyboards.current,
                    all: keyboards.all,
                },
            )
        }

        fn start(&mut self, spoken: Spoken) -> Result<(), DictateFailure> {
            self.dictation = None;
            let (tell, languages) = sync_channel(1);
            let dictation = speech::start(move |preferred, supported| {
                let languages = Languages::choose(&spoken, preferred, supported)?;
                let now = languages.now().to_owned();
                let _ = tell.try_send(languages);
                Some(now)
            });
            self.languages = Some(languages);
            self.dictation = Some(dictation.map_err(|_| DictateFailure::Unavailable)?);
            Ok(())
        }

        fn heard(&mut self) -> Vec<Heard> {
            let Some(dictation) = &self.dictation else {
                return Vec::new();
            };
            // Words that are here now came after the language.
            let words = dictation.heard();
            let languages = self.languages.as_ref();
            let hearing = languages
                .and_then(|languages| languages.try_recv().ok())
                .map(|languages| Hearing {
                    name: keyboard::name(languages.now()).into(),
                    languages,
                });
            hearing
                .map(Heard::In)
                .into_iter()
                .chain(words.into_iter().map(|heard| match heard {
                    speech::Heard::Words { text, end } => Heard::Words { text, end },
                    speech::Heard::Done => Heard::Done,
                    speech::Heard::Failed(failure) => Heard::Failed(match failure {
                        SpeechFailure::Denied => DictateFailure::Denied,
                        SpeechFailure::Unavailable => DictateFailure::Unavailable,
                        SpeechFailure::Language => DictateFailure::Language,
                        SpeechFailure::Interrupted => DictateFailure::Interrupted,
                        SpeechFailure::Failed => DictateFailure::Failed,
                    }),
                }))
                .collect()
        }

        fn stop(&mut self) {
            if let Some(dictation) = &self.dictation {
                dictation.stop();
            }
        }

        fn cancel(&mut self) {
            self.dictation = None;
        }
    }
}
