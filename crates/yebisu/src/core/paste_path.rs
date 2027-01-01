//! Validate the host receipt before it can become shell input. The rule is
//! shared with the compose sheet and the browser demo.
pub(crate) fn escape(path: &str) -> Result<String, String> {
    yebisu_parity::compose::escape_path(path)
        .map_err(|_| "Paste refused: unsafe path from host".into())
}

/// The text of one paste: every path of the host, a space between two.
pub(crate) fn join(paths: &[String]) -> Result<String, String> {
    let escaped: Result<Vec<_>, _> = paths.iter().map(|path| escape(path)).collect();
    escaped.map(|paths| paths.join(" "))
}
