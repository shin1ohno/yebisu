//! A mod that stopped yebisu while it loaded is skipped at the next launch.
//!
//! A marker file stands from before a mod's first publication of a launch is
//! adopted until the frame that drew it. One that an earlier launch left
//! means that yebisu ended in between. The mod is then skipped until it
//! publishes something else; one that ends yebisu again and again only
//! comes back when the person asks for it. Everything here touches the disk:
//! call it off the UI thread.
use super::{Error, Result, notice};
use std::{fs, io::ErrorKind, io::Write, path::PathBuf, sync::LazyLock};
use yebisu_mod_wire as wire;

/// The launches in a row a mod may end before only the person brings it back.
const CRASHES: u64 = 3;
const MAX_BYTES: u64 = 4_096;

/// This launch: the marker of another one was left behind.
static LAUNCH: LazyLock<String> = LazyLock::new(|| {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let nanos = since.map_or(0, |since| since.as_nanos());
    format!("{}-{nanos}", std::process::id())
});

/// The marker of one mod.
#[derive(Clone, Debug)]
pub(crate) struct LoadGuard {
    path: PathBuf,
    root: PathBuf,
    name: String,
    launch: String,
}

struct Marker {
    launch: String,
    digest: String,
    crashes: u64,
}

impl LoadGuard {
    /// The marker of the mod `name` in the state directory `root`.
    pub(crate) fn new(root: PathBuf, name: &str) -> Self {
        // The name is the host's: it never becomes a path.
        let file = wire::bytes_digest(name.as_bytes());
        let file = format!("yebisu-mod-loading-{}.json", file.as_str());
        Self {
            path: root.join(file),
            root,
            name: name.into(),
            launch: LAUNCH.clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn in_launch(mut self, launch: &str) -> Self {
        self.launch = launch.into();
        self
    }

    /// Before `publish` is adopted: skips it if it ended an earlier launch,
    /// else leaves the marker. `asked`: the person wants it tried again,
    /// even where no marker can be written.
    pub(crate) fn begin(&self, publish: &wire::Publish, asked: bool) -> Result<()> {
        let digest = content(publish)?;
        let left = self.left().filter(|marker| marker.launch != self.launch);
        let mut crashes = 0;
        if let Some(marker) = left.filter(|_| !asked) {
            crashes = marker.crashes.saturating_add(1);
            if marker.digest == digest || crashes >= CRASHES {
                return Err(Error::Skipped(notice::plain(&self.name, notice::NAME)));
            }
        }
        let marker = serde_json::json!({
            "launch": self.launch,
            "digest": digest,
            "crashes": crashes,
        });
        match self.write(marker.to_string().as_bytes()) {
            Err(error) if !asked => Err(Error::Marker(error.to_string())),
            Err(error) => {
                // A disk that stays full must not keep the mod away for ever.
                tracing::warn!(%error, "mod loads without a marker");
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// The mod was drawn, or refused without harm.
    pub(crate) fn end(&self) {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                tracing::warn!(%error, "mod loading marker not removed");
            }
            _ => {}
        }
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let pending = self.path.with_extension("pending");
        let mut file = fs::File::create(&pending)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&pending, &self.path)
    }

    fn left(&self) -> Option<Marker> {
        let size = fs::metadata(&self.path).ok()?.len();
        if size > MAX_BYTES {
            return None;
        }
        let bytes = fs::read(&self.path).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        Some(Marker {
            launch: value["launch"].as_str()?.into(),
            digest: value["digest"].as_str()?.into(),
            crashes: value["crashes"].as_u64()?,
        })
    }
}

/// What the mod draws, without the numbers every publication has anew.
fn content(publish: &wire::Publish) -> Result<String> {
    let nodes: Vec<_> = publish.views_full.iter().map(|view| &view.nodes).collect();
    let bytes = serde_json::to_vec(&nodes).map_err(wire::Error::from)?;
    Ok(wire::bytes_digest(&bytes).as_str().to_owned())
}

#[cfg(test)]
#[path = "load_guard_tests.rs"]
mod tests;
