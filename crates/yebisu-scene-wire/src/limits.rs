//! Every bound of docs/remote-scene.md, "Limits the receiver enforces". The
//! encoder keeps to the same numbers, so what it sends is never refused.

/// The wire version in every envelope.
pub const VERSION: u8 = 1;
/// The envelope after its length field: version, type, flags, epoch.
pub const HEADER_BYTES: usize = 8;

/// `TILE`, inflated.
pub const MAX_TILE_MESSAGE: usize = 17 << 20;
/// `PATH`, inflated.
pub const MAX_PATH_MESSAGE: usize = 8 << 20;
/// `DROP`, inflated.
pub const MAX_DROP_MESSAGE: usize = 256 << 10;
/// `FRAME`, inflated.
pub const MAX_FRAME_MESSAGE: usize = 8 << 20;
/// `NOTES`, inflated.
pub const MAX_NOTES_MESSAGE: usize = 1 << 20;
/// `CONTROL`, inflated.
pub const MAX_CONTROL_MESSAGE: usize = 64 << 10;
/// `ACK` and `RESYNC`.
pub const MAX_SMALL_MESSAGE: usize = 64;

/// Window width and height, device pixels.
pub const MAX_WINDOW_SIDE: u16 = 8192;
pub const MIN_SCALE: f32 = 0.5;
pub const MAX_SCALE: f32 = 8.0;
/// Windows open at once.
pub const MAX_WINDOWS: usize = 16;
/// Frames on their way or not yet acknowledged, over all windows. On a line with
/// a long way so many are needed for a list that moves with the finger.
pub const MAX_UNACKNOWLEDGED: usize = 8;
/// So many of them may go whatever they weigh, more only while they are light:
/// see [`MAX_BYTES_AHEAD`] and [`MAX_KEPT_OPERATIONS`].
pub const UNACKNOWLEDGED_AT_ANY_WEIGHT: usize = 2;
/// From so many bytes on their way on, the host waits. A thin line would only
/// fill with pictures that are old when they arrive.
pub const MAX_BYTES_AHEAD: usize = 16 << 10;
/// Lists the receiver keeps per window as a base for the next frame.
pub const KEPT_LISTS: usize = MAX_UNACKNOWLEDGED;
/// Operations in the lists that the receiver keeps of a window. Above this it
/// keeps only the last two.
pub const MAX_KEPT_OPERATIONS: usize = 2 * MAX_OPERATIONS;

pub const MAX_TILE_SIDE: u16 = 4096;
pub const MAX_TILE_PIXELS: usize = 4 << 20;
pub const MAX_TILES: usize = 32_768;
pub const MAX_TILE_BYTES: usize = 192 << 20;

pub const MAX_OPERATIONS: usize = 65_536;
pub const MAX_SEGMENTS: usize = 4096;
pub const MAX_MASKS: usize = 4096;

/// Lines and curves of one path.
pub const MAX_PATH_SEGMENTS: usize = 4096;
pub const MAX_PATH_CONTOURS: usize = 1024;
pub const MAX_PATHS: usize = 1024;
/// Lines and curves of all living paths.
pub const MAX_LIVE_PATH_SEGMENTS: usize = 262_144;
/// Path coordinates, relative to the path's origin.
pub const MAX_PATH_COORDINATE: f32 = 65_536.0;

/// Edges of any rectangle, device pixels, either sign.
pub const MAX_COORDINATE: i32 = 1 << 24;
/// Device pixels.
pub const MAX_SIGMA: f32 = 256.0;
/// Shadow pixels of one frame, in windows.
pub const MAX_SHADOW_WINDOWS: u64 = 16;
/// Pixels of all operations of one frame, in windows: how often each pixel may
/// be painted over, on average. Of 3,602 screens of gallery entries the median
/// has 25 and the most 171.
pub const MAX_PAINTED_WINDOWS: u64 = 256;
/// Lines and curves of one frame, those of a path as often as it is painted.
pub const MAX_PAINTED_SEGMENTS: u64 = 262_144;
/// Different pairs of a coverage tile and a color in one frame. The painter
/// needs a texture for each. The most on those screens were 1,237.
pub const MAX_TINTED_MASKS: u64 = 16_384;
/// Device pixels of an underline.
pub const MAX_THICKNESS: u16 = 256;
/// Degrees, either sign.
pub const MAX_ANGLE: f32 = 3600.0;
/// Position of a gradient stop, either sign; 0 to 1 is the box.
pub const MAX_STOP: f32 = 1000.0;
/// Closest two stops may be: painters divide by the distance.
pub const MIN_STOP_DISTANCE: f32 = 1e-4;
/// Stripe period and checker cell, device pixels.
pub const MIN_PATTERN: f32 = 1.0;
pub const MAX_PATTERN: f32 = 4096.0;
pub const MAX_MATRIX: f32 = 64.0;
pub const MAX_TRANSLATION: f32 = 1_048_576.0;
pub const MIN_DETERMINANT: f32 = 1e-6;

pub const MAX_REGIONS: usize = 8192;
pub const MAX_LINES: usize = 16_384;
/// UTF-8 bytes of one line of text.
pub const MAX_LINE_BYTES: usize = 4096;

/// UTF-8 bytes of the badge on the app's icon.
pub const MAX_BADGE_BYTES: usize = 64;

/// Logical points of a pointer or a scroll step, either sign.
pub const MAX_POINT: f32 = 65_536.0;
/// Entries in one answer of the gallery.
pub const MAX_GALLERY_PAGE: u16 = 200;
/// Entries of each list in what the gallery says about one entry.
pub const MAX_GALLERY_ROWS: usize = 256;

/// Violations within [`STRIKE_WINDOW`] that end the link.
pub const MAX_STRIKES: usize = 3;
pub const STRIKE_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);
