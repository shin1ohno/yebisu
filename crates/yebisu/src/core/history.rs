//! Terminal history policy of every Herdr 2 connection. Production
//! (`core::connect`) and the private peer (`core_mock`) both build their
//! backend here, so a Simulator or host test sees the same wire requests and
//! local retention as the iPad.
//!
//! Both numbers are physical rows. The fork bounds them again by its own
//! caps (100,000 rows, 10,000,000 cells, a 2,000,000-cell replay), so a wide
//! terminal keeps fewer rows than these constants; see `docs/scrollback.md`.
use super::clear_order::ClearOrder;
use sheprd_core_client::{Core, CoreBackend};
use std::io::{Read, Write};

/// Rows of history each attached terminal keeps in its local emulator.
pub(crate) const CORE_SCROLLBACK_LINES: usize = 50_000;

/// Rows of server history asked for on each attach (tab return, reconnect).
pub(crate) const CORE_ATTACH_HISTORY_LINES: u32 = 10_000;

/// The backend for one core connection over `stream`, with the history policy
/// applied and `clear` made to clear the history (`clear_order.rs`).
pub(crate) fn over(
    stream: impl Read + Write + Send + 'static,
) -> sheprd_core_client::Result<CoreBackend> {
    let core = Core::over(ClearOrder(stream))?;
    Ok(
        CoreBackend::new(core, CORE_SCROLLBACK_LINES)
            .with_attach_history(CORE_ATTACH_HISTORY_LINES),
    )
}
