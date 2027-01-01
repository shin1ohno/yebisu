//! A path on the host, as text printed there names it.

/// The longest path asked for (Linux's `PATH_MAX`).
const MAX: usize = 4096;

/// An absolute path, or one under the login folder (`~`, `~/…`). `..` stays
/// as printed: only the host knows where it leads past a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostPath(String);

/// Why printed text gives no path to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathError {
    /// Relative, and nobody said which folder it starts from.
    NoFolder,
    Invalid,
}

fn rooted(text: &str) -> bool {
    text == "~" || text.starts_with("~/") || text.starts_with('/')
}

impl HostPath {
    /// `printed`, from `folder` when it is relative.
    pub(crate) fn resolve(printed: &str, folder: Option<&str>) -> Result<Self, PathError> {
        if printed.is_empty() || printed.len() > MAX || printed.contains('\0') {
            return Err(PathError::Invalid);
        }
        if rooted(printed) {
            return Self::joined("", printed);
        }
        let folder = folder
            .filter(|folder| rooted(folder) && !folder.contains('\0'))
            .ok_or(PathError::NoFolder)?;
        Self::joined(folder, printed)
    }

    fn joined(folder: &str, rest: &str) -> Result<Self, PathError> {
        let whole = format!("{folder}/{rest}");
        let home = whole.trim_start_matches('/').starts_with('~') && !folder.starts_with('/');
        let home = home && !rest.starts_with('/');
        let mut path = String::new();
        for part in whole.split('/').filter(|part| !matches!(*part, "" | ".")) {
            if !(home && path.is_empty()) {
                path.push('/');
            }
            path.push_str(part);
        }
        if path.is_empty() {
            path.push('/');
        }
        (path.len() <= MAX)
            .then_some(Self(path))
            .ok_or(PathError::Invalid)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// The last part, or the whole of a path without one.
    pub(crate) fn name(&self) -> &str {
        self.0
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.0)
    }

    /// `name`, one entry of this folder.
    pub(crate) fn child(&self, name: &str) -> Option<Self> {
        let plain = !name.is_empty() && !name.contains(['/', '\0']) && name != "." && name != "..";
        let path = format!("{}/{name}", self.0.trim_end_matches('/'));
        (plain && path.len() <= MAX).then_some(Self(path))
    }

    /// The folder this is in; `None` at the root.
    pub(crate) fn parent(&self) -> Option<Self> {
        if self.0 == "/" {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((_, "..")) => Some(Self(format!("{}/..", self.0))),
            Some(("", _)) => Some(Self("/".into())),
            Some((folder, _)) => Some(Self(folder.to_owned())),
            None => Some(Self(format!("{}/..", self.0))),
        }
    }
}

/// `text` as one single-quoted word of a POSIX shell.
pub(crate) fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
