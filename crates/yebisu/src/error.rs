#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the command palette requires a window and UI context")]
    PaletteUiContext,
    #[error("invalid history QA configuration: {0}")]
    HistoryConfig(&'static str),
    #[error("incomplete history observation: {0}")]
    HistoryObservation(&'static str),
    #[error("entry fixture rejected a target outside its mock peer set")]
    SettingsFileFixtureTarget,
    #[error("settings file worker unavailable")]
    SettingsFileWorker,
    #[error("settings file mutation guard unavailable")]
    SettingsFileGuard,
    #[error("settings file target changed or was deleted")]
    SettingsFileStale,
    #[error("invalid settings file path")]
    SettingsFilePath,
    #[error("native menu refused: {0}")]
    NativeMenu(&'static str),
    #[error("invalid settings: {0}")]
    Settings(String),
    #[error("Herdr 2: {0}")]
    Core(#[from] sheprd_core_client::Error),
    #[error("terminal backend: {0}")]
    Backend(#[from] sheprd_backend::Error),
    #[error("Herdr 2 input queue is full or disconnected")]
    CoreQueue,
    #[error("Invalid document space selection")]
    CoreDocSelectionInvalid,
    #[error("Document layout unavailable; use Reconnect to refresh")]
    CoreDocSelectionUnavailable,
    #[error("Document space no longer available; use Reconnect to refresh")]
    CoreDocSelectionGone,
    #[error("invalid saved Herdr 2 workspace")]
    CoreState,
    #[error("app log HOME is unavailable")]
    LogHome,
    #[error("app log subscriber is already installed")]
    LogSubscriber,
    #[error("terminal image exceeds limits")]
    PaneImageLimit,
    #[error("terminal image decoding failed: {0}")]
    PaneImageDecode(image::ImageError),
    #[error("invalid authorized_keys line or unexpected key comment")]
    InvalidKeyLine,
    #[error("host is untrusted or its key has changed; authentication refused")]
    UntrustedHost,
    /// The target's saved state changed after the job started (F-4).
    #[error("The host changed while signing in. Scan again.")]
    ChangedMeanwhile,
    /// The scanned key's pin name is not the one the save would use.
    #[error("The SSH options changed after the scan. Scan again.")]
    PinNameMismatch,
    /// A host other saved hosts reach through cannot be deleted.
    #[error("{target} is a jump for {dependants}. Remove it from their SSH options first.")]
    JumpInUse { target: String, dependants: String },
    /// The saved hosts' routes refuse the change (C1.2).
    #[cfg(any(target_os = "ios", test))]
    #[error(transparent)]
    Route(crate::hosts::routes::RouteError),
    /// A route failed at a jump or was refused: the C1.6 text, built from
    /// the failure and the route's saved targets only.
    #[error("{text}")]
    RouteFailed { text: String },
    #[error("could not save or read the connection: {0}")]
    Storage(#[from] std::io::Error),
    #[error("SSH operation failed: {0}")]
    Ssh(String),
    /// An ET start or session failed (et/client.rs); no yebisu-et error
    /// carries a secret.
    #[error("ET: {0}")]
    Et(#[from] yebisu_et::Error),
    #[error(transparent)]
    Forward(#[from] herdr_ssh::forward::Error),
    /// A practice host of the device session (`device_check/practice.rs`).
    #[cfg(any(test, all(target_os = "ios", feature = "device-check")))]
    #[error(transparent)]
    Practice(#[from] crate::device_check::practice::Error),
    #[error("could not open the GPUI window: {0}")]
    Window(String),
    /// The guided device session's catalog, record or state.
    #[cfg(any(test, all(target_os = "ios", feature = "device-check")))]
    #[error(transparent)]
    Check(#[from] yebisu_check::Error),
    /// What the guided device session could not arrange (`device_check`).
    #[cfg(any(test, all(target_os = "ios", feature = "device-check")))]
    #[error("device session: {0}")]
    DeviceCheck(String),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
