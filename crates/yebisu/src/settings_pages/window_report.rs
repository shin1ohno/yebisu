//! The sizes Settings > About shows first, so one screenshot says where a
//! stretched window goes wrong.
//!
//! UIKit has several answers to "how big is this window": the scene's, the
//! `UIWindow`'s (and its transform), the drawing view's and the screen's. A
//! window iPadOS scales as a picture instead of resizing has a scene at its
//! old size; a window put back behind a resized scene has a scene at the new
//! size and a window at the old one. The text lists them side by side. It is
//! built each time the page is drawn and is never logged.

/// Sizes in UIKit points for one window at one moment (herdr-uikit
/// `WindowGeometry`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sizes {
    pub(crate) scene: (f64, f64),
    pub(crate) window: (f64, f64),
    /// Horizontal and vertical scale of the window's transform; 1 and 1
    /// without one.
    pub(crate) window_scaling: (f64, f64),
    pub(crate) view: (f64, f64),
    pub(crate) screen: (f64, f64),
    /// Pixels per point of the screen.
    pub(crate) screen_scale: f64,
    pub(crate) external_screen: bool,
}

#[cfg(not(test))]
impl From<herdr_uikit::WindowGeometry> for Sizes {
    fn from(geometry: herdr_uikit::WindowGeometry) -> Self {
        Self {
            scene: geometry.scene,
            window: geometry.window,
            window_scaling: geometry.window_scale,
            view: geometry.view,
            screen: geometry.screen,
            screen_scale: geometry.screen_scale,
            external_screen: geometry.external_screen,
        }
    }
}

/// What the page shows. `sizes` is `None` without a live window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Report {
    pub(crate) build: Option<String>,
    pub(crate) zoom_percent: u16,
    pub(crate) sizes: Option<Sizes>,
    /// The safe area's top and bottom edges, in points.
    pub(crate) safe_area: (f32, f32),
}

/// A length with at most `places` decimals and no trailing zeros.
fn number(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn pair((width, height): (f64, f64), places: usize) -> String {
    format!("{} x {}", number(width, places), number(height, places))
}

impl Report {
    /// The lines of the page, the build and zoom first.
    pub(crate) fn text(&self) -> String {
        let build = self.build.as_deref().unwrap_or("unknown");
        let mut text = format!("Build {build} · Zoom {}%", self.zoom_percent);
        match &self.sizes {
            Some(sizes) => {
                text.push_str(&format!(
                    "\nScene {}\nWindow {}, scaling {}\nView {}\nScreen {} @{}, {}",
                    pair(sizes.scene, 1),
                    pair(sizes.window, 1),
                    pair(sizes.window_scaling, 3),
                    pair(sizes.view, 1),
                    pair(sizes.screen, 1),
                    number(sizes.screen_scale, 2),
                    if sizes.external_screen {
                        "external"
                    } else {
                        "built in"
                    },
                ));
            }
            None => text.push_str("\nSizes are not available: this window has no live scene."),
        }
        let (top, bottom) = self.safe_area;
        text.push_str(&format!(
            "\nSafe area {} / {}",
            number(f64::from(top), 1),
            number(f64::from(bottom), 1)
        ));
        text
    }
}

/// The sizes UIKit reports for `window` now; `None` off iOS and without a
/// live scene.
#[cfg(not(test))]
pub(crate) fn read_sizes(window: &gpui::Window) -> Option<Sizes> {
    herdr_uikit::window_geometry(window.window_handle()).map(Sizes::from)
}

/// Host tests have no scene.
#[cfg(test)]
pub(crate) fn read_sizes(_: &gpui::Window) -> Option<Sizes> {
    None
}

/// The bundle's build number (`CFBundleVersion`); `None` off iOS.
pub(crate) fn build_number() -> Option<String> {
    bundle_value("CFBundleVersion")
}

/// The bundle's version, or this crate's off iOS.
pub(crate) fn version() -> String {
    bundle_value("CFBundleShortVersionString")
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

#[cfg(target_os = "ios")]
fn bundle_value(key: &str) -> Option<String> {
    use objc2_foundation::{NSBundle, NSString};
    let value = NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str(key))?;
    value.downcast_ref::<NSString>().map(ToString::to_string)
}

#[cfg(not(target_os = "ios"))]
fn bundle_value(_: &str) -> Option<String> {
    None
}

#[cfg(test)]
#[path = "window_report_tests.rs"]
mod tests;
