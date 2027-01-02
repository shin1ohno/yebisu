//! The style subset the prototype draws, read from wire operations.
use crate::mod_view::{Error, Result};
use yebisu_mod_wire as wire;

/// The style subset, in points and 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Style {
    pub(crate) width: Option<f32>,
    pub(crate) height: Option<f32>,
    pub(crate) padding: f32,
    pub(crate) gap: f32,
    pub(crate) grow: bool,
    pub(crate) fill: bool,
    pub(crate) full_width: bool,
    pub(crate) center: bool,
    pub(crate) background: Option<u32>,
    pub(crate) color: Option<u32>,
    /// Text of this size at 100% app zoom, here and in what inherits it.
    pub(crate) text_size: Option<f32>,
    pub(crate) max_height: Option<f32>,
    /// The text is cut after this many lines.
    pub(crate) lines: Option<usize>,
    /// The node scrolls what does not fit it.
    pub(crate) scroll_x: bool,
    pub(crate) scroll_y: bool,
    /// Placed by `left` and `top` in its parent, over the others.
    pub(crate) absolute: bool,
    pub(crate) left: Option<f32>,
    pub(crate) top: Option<f32>,
    /// What does not fit the node is not drawn.
    pub(crate) clip: bool,
    pub(crate) visible: Option<bool>,
    pub(crate) opacity: Option<f32>,
    /// The blur asked for behind the node (`draw::look::fill`).
    pub(crate) blur: Option<f32>,
}

/// The text sizes a mod may ask for, in points.
const TEXT_SIZES: std::ops::RangeInclusive<f32> = 6.0..=96.0;

impl Style {
    pub(super) fn nullary(&mut self, name: &str) -> Result<()> {
        match name {
            "flex_1" => self.grow = true,
            "size_full" => self.fill = true,
            "items_center" => self.center = true,
            "w_full" => self.full_width = true,
            "absolute" => self.absolute = true,
            // Every box is already the one its children are placed in.
            "relative" => {}
            "overflow_hidden" => self.clip = true,
            "invisible" => self.visible = Some(false),
            "visible" => self.visible = Some(true),
            other => return Err(Error::UnsupportedOp(other.into())),
        }
        Ok(())
    }

    pub(super) fn param(&mut self, name: &str, args: &[wire::Argument]) -> Result<()> {
        match name {
            "w" => self.width = Some(dimension(name, args)?),
            "h" => self.height = Some(dimension(name, args)?),
            "size" => {
                self.width = Some(dimension(name, args)?);
                self.height = self.width;
            }
            "left" => self.left = Some(offset(name, args)?),
            "top" => self.top = Some(offset(name, args)?),
            "opacity" => self.opacity = Some(dimension(name, args)?.min(1.)),
            "backdrop_blur" => self.blur = Some(dimension(name, args)?),
            "max_h" => self.max_height = Some(dimension(name, args)?),
            "line_clamp" => self.lines = Some(dimension(name, args)?.max(1.) as usize),
            "text_size" => {
                let points = dimension(name, args)?;
                self.text_size = Some(points.clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end()));
            }
            "p" => self.padding = dimension(name, args)?,
            "gap" => self.gap = dimension(name, args)?,
            "bg" => self.background = color(args),
            "text_color" => self.color = color(args),
            other => return Err(Error::UnsupportedOp(other.into())),
        }
        Ok(())
    }
}

/// A length the wire checked to be finite and positive, held to the wire's
/// coordinate range so it stays finite as `f32`.
pub(super) fn points(value: f64) -> f32 {
    value.min(wire::limits::COORDINATE_ABS) as f32
}

fn dimension(name: &str, args: &[wire::Argument]) -> Result<f32> {
    match args {
        [wire::Argument::Dimension(v)] => Ok(points(*v)),
        // The capture runner writes every number of a mod this way.
        [wire::Argument::Number(v)] if *v >= 0. => Ok(points(*v)),
        _ => Err(Error::StyleArgument(name.into())),
    }
}

/// A place, which can be before the parent's edge.
fn offset(name: &str, args: &[wire::Argument]) -> Result<f32> {
    let limit = wire::limits::COORDINATE_ABS;
    match args {
        [
            wire::Argument::Number(v)
            | wire::Argument::Coordinate(v)
            | wire::Argument::Dimension(v),
        ] if v.is_finite() => Ok(v.clamp(-limit, limit) as f32),
        _ => Err(Error::StyleArgument(name.into())),
    }
}

/// A colour as 0xRRGGBBAA: `#rgb`, `#rrggbb` or `#rrggbbaa` text, or the
/// number of six or eight digits. An unreadable one is `None`, the node's
/// default colour: one bad colour never hides a whole view.
pub(super) fn color(args: &[wire::Argument]) -> Option<u32> {
    match args {
        [wire::Argument::Text(text)] => hashed(text),
        [wire::Argument::Number(v)] if v.fract() == 0. && *v >= 0. => {
            if *v <= f64::from(0xFF_FFFF_u32) {
                Some(opaque(*v as u32))
            } else {
                (*v <= f64::from(u32::MAX)).then_some(*v as u32)
            }
        }
        _ => None,
    }
}

fn opaque(rgb: u32) -> u32 {
    (rgb << 8) | 0xFF
}

fn hashed(text: &str) -> Option<u32> {
    hex(text.strip_prefix('#')?)
}

/// `digits` as 0xRRGGBBAA.
pub(super) fn hex(digits: &str) -> Option<u32> {
    // `from_str_radix` alone would take a leading `+`.
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        3 => {
            let digit = |shift: u32| ((value >> shift) & 0xF) * 0x11;
            Some(opaque((digit(8) << 16) | (digit(4) << 8) | digit(0)))
        }
        6 => Some(opaque(value)),
        8 => Some(value),
        _ => None,
    }
}
