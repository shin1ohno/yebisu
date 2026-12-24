//! Finger and trackpad swipes on rows and on the header (docs/parity.md). The
//! decisions are in `yebisu_parity::gesture`; this file feeds it GPUI events.

/// Every swipe in progress.
#[derive(Debug, Default)]
pub(crate) struct SwipeState {}
