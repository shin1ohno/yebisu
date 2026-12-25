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
    /// The key left, and the connection ended before the host confirmed it.
    #[error("Esc may have arrived; check the agent before sending another")]
    EscUnsure,
    #[error(transparent)]
    Parity(#[from] yebisu_parity::Error),
    #[error("invalid settings: {0}")]
    Settings(String),
    #[error("Herdr 2: {0}")]
    Core(#[from] sheprd_core_client::Error),
    #[error("terminal backend: {0}")]
    Backend(#[from] sheprd_backend::Error),
    #[cfg(any(target_os = "ios", test))]
    #[error(transparent)]
    CoreStart(#[from] crate::core::StartFailure),
    /// A core this app cannot use, and what to update (`core/mismatch.rs`).
    #[error("{0}")]
    CoreMismatch(String),
    #[error("Herdr 2 input queue is full or disconnected")]
    CoreQueue,
    /// The connection's command queue has no room now; the input can wait.
    #[error("input queue is full")]
    InputQueueFull,
    #[error("Invalid document space selection")]
    CoreDocSelectionInvalid,
    #[error("Document layout unavailable; use Reconnect to refresh")]
    CoreDocSelectionUnavailable,
    #[error("Document space no longer available; use Reconnect to refresh")]
    CoreDocSelectionGone,
    /// Another core answered than the one the dialed row was listed by.
    #[error("Herdr 2 session changed; tap its refreshed row")]
    CoreChanged,
    /// The host takes only a running Herdr 2 (`core/running_only.rs`).
    #[error(
        "{space} is not running on {host}, and this iPad may not start it. \
         Start it there and tap Reconnect, or turn off \"Connect only to a running Herdr 2\" \
         in Edit host."
    )]
    SpaceNotRunning { space: String, host: String },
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
    /// Pasted text that is no host list this iPad can use.
    #[error("No host was added: {0}.")]
    HostList(String),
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
    /// The sign-in worked and the shell refused the check: nothing is known
    /// about Herdr on the host, so it is not called missing.
    #[error(
        "Signed in, but this host could not run the Herdr check ({0}). It needs /bin/sh, \
         so a Windows host cannot be used yet."
    )]
    HerdrCheck(String),
    #[error("SSH operation failed: {0}")]
    Ssh(String),
    /// An ET start or session failed (et/client.rs); no yebisu-et error
    /// carries a secret.
    #[error("ET: {0}")]
    Et(#[from] yebisu_et::Error),
    #[error(transparent)]
    Forward(#[from] herdr_ssh::forward::Error),
    #[error("could not open the GPUI window: {0}")]
    Window(String),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
