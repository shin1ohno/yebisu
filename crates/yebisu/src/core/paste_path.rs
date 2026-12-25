//! Validate the host receipt before it can become shell input. The rule is
//! shared with the compose sheet and the browser demo.
pub(super) fn escape(path: &str) -> Result<String, String> {
    yebisu_parity::compose::escape_path(path)
        .map_err(|_| "Paste refused: unsafe path from host".into())
}
