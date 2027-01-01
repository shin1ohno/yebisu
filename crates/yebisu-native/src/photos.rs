//! Apple's photo picker. It runs outside the app's process, so yebisu sees
//! only the photos that the person picks and needs no permission.
#![allow(
    unsafe_code,
    reason = "PHPickerViewController, its delegate, and blocks that UIKit calls"
)]
use crate::{
    Error, Result,
    bindings::{PickerConfiguration, PickerController, PickerFilter, PickerResult},
};
use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, ProtocolObject},
};
use objc2_foundation::{
    NSArray, NSData, NSError, NSItemProvider, NSObjectProtocol, NSProgress, NSString,
};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIImage, UIPresentationController, UIViewController,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};

/// The types that a photo can come as without another conversion.
const TYPES: [&str; 4] = [
    "public.png",
    "public.jpeg",
    "com.compuserve.gif",
    "org.webmproject.webp",
];
/// Everything else that is an image comes as a JPEG of this quality.
const ANY_IMAGE: &str = "public.image";
const QUALITY: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoFailure {
    /// The photo could not be read, for example while the iPad is offline.
    Unreadable,
    /// The item is no image.
    Unsupported,
    /// The photo is over the limit.
    TooLarge,
}

/// What the picker says, `Closed` first, then one event for each photo.
#[derive(Debug, PartialEq, Eq)]
pub enum PickEvent {
    /// The picker closed with this many photos.
    Closed { count: usize },
    /// A photo is here; `index` counts from 0 in the order of picking.
    Loaded { index: usize, bytes: Vec<u8> },
    /// A photo could not be read.
    Failed { index: usize, reason: PhotoFailure },
}

struct State {
    events: SyncSender<PickEvent>,
    stop: Arc<AtomicBool>,
    photos: usize,
    bytes: usize,
    done: Cell<bool>,
    loads: RefCell<Vec<Retained<NSProgress>>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and `Delegate` has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "YebisuPhotoPickerDelegate"]
    #[ivars = State]
    struct Delegate;

    impl Delegate {
        // PHPickerViewControllerDelegate's one method.
        #[unsafe(method(picker:didFinishPicking:))]
        fn finished(&self, picker: &PickerController, results: &NSArray<PickerResult>) {
            picker.dismissViewControllerAnimated_completion(true, None);
            self.take(results);
        }
    }

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIAdaptivePresentationControllerDelegate for Delegate {
        // Swiped down: UIKit does not call the picker's delegate.
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn swiped(&self, _: &UIPresentationController) {
            self.take(&NSArray::new());
        }
    }
);

impl Delegate {
    fn new(state: State, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(state);
        // SAFETY: NSObject's `init` takes no argument.
        unsafe { msg_send![super(this), init] }
    }

    /// Takes the answer of the picker, once.
    fn take(&self, results: &NSArray<PickerResult>) {
        let state = self.ivars();
        if state.done.replace(true) {
            return;
        }
        let count = results.len().min(state.photos);
        // The channel has room for this event and one for each photo.
        let _ = state.events.try_send(PickEvent::Closed { count });
        for (index, result) in results.iter().take(count).enumerate() {
            if let Some(load) = self.load(index, &result.itemProvider()) {
                state.loads.borrow_mut().push(load);
            }
        }
    }

    fn load(&self, index: usize, provider: &NSItemProvider) -> Option<Retained<NSProgress>> {
        let state = self.ivars();
        let events = state.events.clone();
        let known = TYPES
            .into_iter()
            .find(|name| provider.hasItemConformingToTypeIdentifier(&NSString::from_str(name)));
        let name = NSString::from_str(known.unwrap_or(ANY_IMAGE));
        if known.is_none() && !provider.hasItemConformingToTypeIdentifier(&name) {
            let reason = PhotoFailure::Unsupported;
            let _ = events.try_send(PickEvent::Failed { index, reason });
            return None;
        }
        let stop = state.stop.clone();
        let limit = state.bytes;
        let done = RcBlock::new(move |data: *mut NSData, _: *mut NSError| {
            if stop.load(Ordering::Acquire) {
                return;
            }
            // SAFETY: UIKit passes nil or an object that lives for this call.
            let data = unsafe { data.as_ref() };
            let bytes = match (data, known) {
                (Some(data), Some(_)) => copy(data, limit),
                (Some(data), None) => as_jpeg(data, limit),
                (None, _) => Err(PhotoFailure::Unreadable),
            };
            let _ = events.try_send(match bytes {
                Ok(bytes) => PickEvent::Loaded { index, bytes },
                Err(reason) => PickEvent::Failed { index, reason },
            });
        });
        // SAFETY: the block runs on a background queue. All that it holds is
        // Send: a sender, a flag and plain values.
        Some(unsafe {
            provider.loadDataRepresentationForTypeIdentifier_completionHandler(&name, &done)
        })
    }
}

fn copy(data: &NSData, limit: usize) -> std::result::Result<Vec<u8>, PhotoFailure> {
    if data.len() > limit {
        return Err(PhotoFailure::TooLarge);
    }
    Ok(data.to_vec())
}

/// A type that yebisu cannot decode, as a JPEG that says how to turn it.
fn as_jpeg(data: &NSData, limit: usize) -> std::result::Result<Vec<u8>, PhotoFailure> {
    if data.len() > limit {
        return Err(PhotoFailure::TooLarge);
    }
    let image = UIImage::imageWithData(data).ok_or(PhotoFailure::Unsupported)?;
    let jpeg = image
        .jpeg_representation(QUALITY)
        .ok_or(PhotoFailure::Unreadable)?;
    copy(&jpeg, limit)
}

/// The picker on the screen, or the photos that still load. Dropping it stops
/// both.
pub struct Picker {
    controller: Retained<PickerController>,
    /// UIKit holds its delegates weakly.
    delegate: Retained<Delegate>,
    events: Receiver<PickEvent>,
    stop: Arc<AtomicBool>,
}

impl Picker {
    /// The next event, if there is one.
    pub fn next_event(&self) -> Option<PickEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for load in self.delegate.ivars().loads.take() {
            load.cancel();
        }
        if !self.delegate.ivars().done.replace(true) {
            self.controller
                .dismissViewControllerAnimated_completion(true, None);
        }
    }
}

/// The view controller of a window, to show a panel over it.
pub(crate) fn controller(window: &impl HasWindowHandle) -> Result<Retained<UIViewController>> {
    let handle = window.window_handle().map_err(|_| Error::NoWindow)?;
    let RawWindowHandle::UiKit(handle) = handle.as_raw() else {
        return Err(Error::NoWindow);
    };
    let controller: NonNull<UIViewController> =
        handle.ui_view_controller.ok_or(Error::NoWindow)?.cast();
    // SAFETY: the handle names the live view controller of a window that
    // `window` borrows, and this runs on the main thread (`present`).
    unsafe { Retained::retain(controller.as_ptr()) }.ok_or(Error::NoWindow)
}

/// Shows the picker over `window`: only screenshots, or every image. It closes
/// by itself after the first photo when `photos` is 1. `bytes` is the most of
/// one photo.
pub fn present(
    window: &impl HasWindowHandle,
    screenshots: bool,
    photos: usize,
    bytes: usize,
) -> Result<Picker> {
    let main = MainThreadMarker::new().ok_or(Error::NoWindow)?;
    let owner = controller(window)?;
    if owner.presentedViewController().is_some() {
        return Err(Error::Busy);
    }
    let configuration = PickerConfiguration::new();
    // 0 would mean that there is no limit.
    configuration.setSelectionLimit(isize::try_from(photos.max(1)).unwrap_or(1));
    configuration.setPreferredAssetRepresentationMode(PickerConfiguration::COMPATIBLE);
    let filter = if screenshots {
        PickerFilter::screenshots()
    } else {
        PickerFilter::images()
    };
    configuration.setFilter(Some(&filter));
    let picker =
        PickerController::initWithConfiguration(PickerController::alloc(main), &configuration);
    let (send, events) = sync_channel(photos.max(1) + 1);
    let stop = Arc::new(AtomicBool::new(false));
    let delegate = Delegate::new(
        State {
            events: send,
            stop: stop.clone(),
            photos: photos.max(1),
            bytes,
            done: Cell::new(false),
            loads: RefCell::default(),
        },
        main,
    );
    // SAFETY: `Delegate` implements the picker's one delegate method, and
    // `Picker` keeps it for as long as the panel can call it.
    unsafe { picker.setDelegate(Some(&delegate)) };
    let shown = MainThreadBound::new((owner, picker.clone(), delegate.clone()), main);
    // UIKit asks the text input for its state while it shows a panel. GPUI
    // runs this call, so the panel waits for the next turn of the main loop.
    DispatchQueue::main().exec_async(move || {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        let (owner, picker, delegate) = shown.into_inner(main);
        if delegate.ivars().done.get() {
            return;
        }
        if owner.presentedViewController().is_some() {
            delegate.take(&NSArray::new());
            return;
        }
        if let Some(presentation) = picker.presentationController() {
            // SAFETY: the delegate is weak, and `Picker` keeps it.
            unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        }
        owner.presentViewController_animated_completion(&picker, true, None);
    });
    Ok(Picker {
        controller: picker,
        delegate,
        events,
        stop,
    })
}
