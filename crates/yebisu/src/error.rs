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
    #[error("could not save or read the connection: {0}")]
    Storage(#[from] std::io::Error),
    #[error("SSH operation failed: {0}")]
    Ssh(String),
    #[error(transparent)]
    Forward(#[from] herdr_ssh::forward::Error),
    #[error("could not open the GPUI window: {0}")]
    Window(String),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
