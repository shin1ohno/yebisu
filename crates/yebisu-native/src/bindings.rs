//! The classes of PhotosUI and Speech that this crate uses.
//!
//! `objc2-photos-ui` 0.3.2 has `PHPickerViewController` for macOS only, and
//! neither it nor `objc2-speech` is in yebisu's lock file. The names, types
//! and method families follow Apple's headers (iOS 26 SDK).
#![allow(unsafe_code, non_snake_case, reason = "Objective-C class declarations")]
use block2::DynBlock;
use objc2::{
    extern_class, extern_conformance, extern_methods,
    rc::{Allocated, Retained},
    runtime::NSObject,
};
use objc2_avf_audio::AVAudioPCMBuffer;
use objc2_foundation::{
    NSCopying, NSError, NSInteger, NSItemProvider, NSLocale, NSObjectProtocol, NSOperationQueue,
    NSSet, NSString,
};
use objc2_ui_kit::{UIResponder, UIViewController};

#[link(name = "PhotosUI", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Speech", kind = "framework")]
unsafe extern "C" {}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "PHPickerFilter"]
    pub(crate) struct PickerFilter;
);

impl PickerFilter {
    extern_methods!(
        #[unsafe(method(imagesFilter))]
        #[unsafe(method_family = none)]
        pub(crate) fn images() -> Retained<PickerFilter>;

        #[unsafe(method(screenshotsFilter))]
        #[unsafe(method_family = none)]
        pub(crate) fn screenshots() -> Retained<PickerFilter>;
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "PHPickerConfiguration"]
    pub(crate) struct PickerConfiguration;
);

impl PickerConfiguration {
    /// `PHPickerConfigurationAssetRepresentationModeCompatible`: a HEIC photo
    /// comes as a JPEG.
    pub(crate) const COMPATIBLE: NSInteger = 2;

    extern_methods!(
        #[unsafe(method(new))]
        #[unsafe(method_family = new)]
        pub(crate) fn new() -> Retained<Self>;

        #[unsafe(method(setSelectionLimit:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setSelectionLimit(&self, limit: NSInteger);

        #[unsafe(method(setFilter:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setFilter(&self, filter: Option<&PickerFilter>);

        #[unsafe(method(setPreferredAssetRepresentationMode:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setPreferredAssetRepresentationMode(&self, mode: NSInteger);
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "PHPickerResult"]
    pub(crate) struct PickerResult;
);

impl PickerResult {
    extern_methods!(
        #[unsafe(method(itemProvider))]
        #[unsafe(method_family = none)]
        pub(crate) fn itemProvider(&self) -> Retained<NSItemProvider>;
    );
}

extern_class!(
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "PHPickerViewController"]
    pub(crate) struct PickerController;
);

extern_conformance!(
    unsafe impl NSObjectProtocol for PickerController {}
);

impl PickerController {
    extern_methods!(
        #[unsafe(method(initWithConfiguration:))]
        #[unsafe(method_family = init)]
        pub(crate) fn initWithConfiguration(
            this: Allocated<Self>,
            configuration: &PickerConfiguration,
        ) -> Retained<Self>;

        /// # Safety
        /// The delegate implements `picker:didFinishPicking:`. It is weak.
        #[unsafe(method(setDelegate:))]
        #[unsafe(method_family = none)]
        pub(crate) unsafe fn setDelegate(&self, delegate: Option<&NSObject>);
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "SFSpeechRecognizer"]
    pub(crate) struct Recognizer;
);

impl Recognizer {
    /// `SFSpeechRecognizerAuthorizationStatusAuthorized`.
    pub(crate) const AUTHORIZED: NSInteger = 3;

    extern_methods!(
        #[unsafe(method(supportedLocales))]
        #[unsafe(method_family = none)]
        pub(crate) fn supportedLocales() -> Retained<NSSet<NSLocale>>;

        /// # Safety
        /// Info.plist has `NSSpeechRecognitionUsageDescription`; without it
        /// the system ends the app. The block can run on any thread.
        #[unsafe(method(requestAuthorization:))]
        #[unsafe(method_family = none)]
        pub(crate) unsafe fn requestAuthorization(handler: &DynBlock<dyn Fn(NSInteger)>);

        #[unsafe(method(initWithLocale:))]
        #[unsafe(method_family = init)]
        pub(crate) fn initWithLocale(
            this: Allocated<Self>,
            locale: &NSLocale,
        ) -> Option<Retained<Self>>;

        #[unsafe(method(isAvailable))]
        #[unsafe(method_family = none)]
        pub(crate) fn isAvailable(&self) -> bool;

        #[unsafe(method(supportsOnDeviceRecognition))]
        #[unsafe(method_family = none)]
        pub(crate) fn supportsOnDeviceRecognition(&self) -> bool;

        #[unsafe(method(setQueue:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setQueue(&self, queue: &NSOperationQueue);

        /// # Safety
        /// The block runs on the recognizer's queue, not on this thread.
        #[unsafe(method(recognitionTaskWithRequest:resultHandler:))]
        #[unsafe(method_family = none)]
        pub(crate) unsafe fn recognitionTask(
            &self,
            request: &RecognitionRequest,
            handler: &DynBlock<dyn Fn(*mut RecognitionResult, *mut NSError)>,
        ) -> Retained<RecognitionTask>;
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "SFSpeechAudioBufferRecognitionRequest"]
    pub(crate) struct RecognitionRequest;
);

impl RecognitionRequest {
    extern_methods!(
        #[unsafe(method(new))]
        #[unsafe(method_family = new)]
        pub(crate) fn new() -> Retained<Self>;

        #[unsafe(method(setShouldReportPartialResults:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setShouldReportPartialResults(&self, on: bool);

        #[unsafe(method(setAddsPunctuation:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setAddsPunctuation(&self, on: bool);

        #[unsafe(method(setRequiresOnDeviceRecognition:))]
        #[unsafe(method_family = none)]
        pub(crate) fn setRequiresOnDeviceRecognition(&self, on: bool);

        /// Apple documents this for the audio tap's own thread.
        #[unsafe(method(appendAudioPCMBuffer:))]
        #[unsafe(method_family = none)]
        pub(crate) fn appendAudioPCMBuffer(&self, buffer: &AVAudioPCMBuffer);

        #[unsafe(method(endAudio))]
        #[unsafe(method_family = none)]
        pub(crate) fn endAudio(&self);
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "SFSpeechRecognitionTask"]
    pub(crate) struct RecognitionTask;
);

impl RecognitionTask {
    extern_methods!(
        #[unsafe(method(cancel))]
        #[unsafe(method_family = none)]
        pub(crate) fn cancel(&self);
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "SFTranscription"]
    pub(crate) struct Transcription;
);

impl Transcription {
    extern_methods!(
        #[unsafe(method(formattedString))]
        #[unsafe(method_family = none)]
        pub(crate) fn formattedString(&self) -> Retained<NSString>;
    );
}

extern_class!(
    #[unsafe(super(NSObject))]
    #[name = "SFSpeechRecognitionResult"]
    pub(crate) struct RecognitionResult;
);

impl RecognitionResult {
    extern_methods!(
        #[unsafe(method(bestTranscription))]
        #[unsafe(method_family = none)]
        pub(crate) fn bestTranscription(&self) -> Retained<Transcription>;

        #[unsafe(method(isFinal))]
        #[unsafe(method_family = none)]
        pub(crate) fn isFinal(&self) -> bool;

        /// Set on the last result of an utterance.
        #[unsafe(method(speechRecognitionMetadata))]
        #[unsafe(method_family = none)]
        pub(crate) fn speechRecognitionMetadata(&self) -> Option<Retained<NSObject>>;
    );
}

// Apple's headers: NS_SWIFT_SENDABLE, or copied by the framework.
extern_conformance!(
    unsafe impl NSObjectProtocol for PickerConfiguration {}
);
extern_conformance!(
    unsafe impl NSCopying for PickerConfiguration {}
);
