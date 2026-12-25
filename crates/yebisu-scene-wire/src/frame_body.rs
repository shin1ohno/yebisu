//! The body of `FRAME`:
//!
//! ```text
//! u32 window, u32 frame, u32 base (0: keyframe), u16 width, u16 height, f32 scale
//! u16 masks in the table, u16 runs, each: u16 first, u16 count, count * area
//! u16 segments, each: 0 COPY    u32 from, u32 count, i16 dx, i16 dy
//!                     1 LITERAL u32 count, operations
//! ```
//!
//! The mask table starts as the base's, or empty; runs replace entries. A
//! copied operation keeps its mask index and moves by `dx, dy`.

use crate::{
    Error, Op, Result, Viewport,
    bytes::{Put, Reader},
    error::at_most,
    geometry::Area,
    limits::{MAX_FRAME_MESSAGE, MAX_MASKS, MAX_OPERATIONS, MAX_SEGMENTS, MAX_SHADOW_WINDOWS},
    op::Resources,
    op_codec::{MAX_OP_BYTES, put_op, read_op},
};

const COPY: u8 = 0;
const LITERAL: u8 = 1;

/// Whatever the limits allow in one frame fits into its message.
const _: () = assert!(
    MAX_OPERATIONS * MAX_OP_BYTES + MAX_MASKS * 12 + MAX_SEGMENTS * 13 + 64 <= MAX_FRAME_MESSAGE
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameHead {
    pub window: u32,
    pub frame: u32,
    /// The frame whose list the copies refer to; 0 for none.
    pub base: u32,
    pub viewport: Viewport,
}

/// The operations of one frame with the mask table they were sent with.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct List {
    pub ops: Vec<Op>,
    pub masks: Vec<Area>,
    /// Mask of each operation.
    pub index: Vec<u16>,
}

/// The list that copies refer to.
#[derive(Clone, Copy)]
pub(crate) struct Base<'a> {
    pub ops: &'a [Op],
    pub masks: &'a [Area],
    pub index: &'a [u16],
}

/// Where the next operations of a list come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Segment {
    Copy {
        from: usize,
        count: usize,
        dx: i16,
        dy: i16,
    },
    /// The next `count` operations of the new list.
    Literal { count: usize },
}

pub(crate) fn put_frame(
    out: &mut Vec<u8>,
    head: &FrameHead,
    base_masks: &[Area],
    list: &List,
    segments: &[Segment],
    resources: &impl Resources,
) {
    // Every count below is bounded by a limit that fits.
    let short = |value: usize| u16::try_from(value).unwrap_or(u16::MAX);
    let long = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    out.put_u32(head.window);
    out.put_u32(head.frame);
    out.put_u32(head.base);
    out.put_u16(head.viewport.width);
    out.put_u16(head.viewport.height);
    out.put_f32(head.viewport.scale);
    out.put_u16(short(list.masks.len()));
    let runs = changed_runs(base_masks, &list.masks);
    out.put_u16(short(runs.len()));
    for (first, masks) in runs {
        out.put_u16(short(first));
        out.put_u16(short(masks.len()));
        for mask in masks {
            mask.put(out);
        }
    }
    out.put_u16(short(segments.len()));
    let mut ops = list.ops.iter().zip(&list.index);
    for segment in segments {
        match *segment {
            Segment::Copy {
                from,
                count,
                dx,
                dy,
            } => {
                out.put_u8(COPY);
                out.put_u32(long(from));
                out.put_u32(long(count));
                out.put_i16(dx);
                out.put_i16(dy);
                ops.by_ref().take(count).for_each(drop);
            }
            Segment::Literal { count } => {
                out.put_u8(LITERAL);
                out.put_u32(long(count));
                for (op, mask) in ops.by_ref().take(count) {
                    put_op(out, op, *mask, resources);
                }
            }
        }
    }
}

/// Runs of entries that differ from the base table, or are new.
fn changed_runs<'a>(base: &[Area], masks: &'a [Area]) -> Vec<(usize, &'a [Area])> {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < masks.len() {
        let changed = |at: &usize| *at < masks.len() && base.get(*at) != masks.get(*at);
        let end = (at..).find(|at| !changed(at)).unwrap_or(masks.len());
        match masks.get(at..end) {
            Some(run) if !run.is_empty() => runs.push((at, run)),
            _ => {}
        }
        at = end.max(at + 1);
    }
    runs
}

pub(crate) fn read_head(reader: &mut Reader<'_>) -> Result<FrameHead> {
    let head = FrameHead {
        window: reader.u32()?,
        frame: reader.u32()?,
        base: reader.u32()?,
        viewport: Viewport {
            width: reader.u16()?,
            height: reader.u16()?,
            scale: reader.f32()?,
        },
    };
    head.viewport.check()?;
    Ok(head)
}

/// Reads the rest of the body. `base` is the list that `head.base` names.
pub(crate) fn read_list(
    mut reader: Reader<'_>,
    head: &FrameHead,
    base: Option<Base<'_>>,
    resources: &impl Resources,
) -> Result<List> {
    let window = Area::window(head.viewport.width, head.viewport.height);
    let masks = read_masks(&mut reader, window, base)?;
    let mut list = List {
        masks,
        ..List::default()
    };
    let count = usize::from(reader.u16()?);
    at_most("segments", count, MAX_SEGMENTS)?;
    let mut shadow_pixels = 0;
    for _ in 0..count {
        let start = list.ops.len();
        let tag = reader.u8()?;
        match tag {
            COPY => read_copy(&mut reader, base, &mut list)?,
            LITERAL => {
                let count = long_count(&mut reader)?;
                at_most("operations", start.saturating_add(count), MAX_OPERATIONS)?;
                for _ in 0..count {
                    let (op, mask) = read_op(&mut reader, &list.masks, resources)?;
                    list.ops.push(op);
                    list.index.push(mask);
                }
            }
            value => {
                return Err(Error::Unknown {
                    what: "segment",
                    value: value.into(),
                });
            }
        }
        let added = list.ops.get(start..).unwrap_or_default();
        shadow_pixels += added.iter().map(Op::shadow_pixels).sum::<u64>();
        check_shadows(shadow_pixels, window)?;
    }
    reader.finish()?;
    Ok(list)
}

pub(crate) fn check_shadows(pixels: u64, window: Area) -> Result<()> {
    let max = MAX_SHADOW_WINDOWS * window.pixels();
    if pixels > max {
        return Err(Error::Limit {
            what: "shadow pixels",
            value: pixels,
            max,
        });
    }
    Ok(())
}

fn read_masks(reader: &mut Reader<'_>, window: Area, base: Option<Base<'_>>) -> Result<Vec<Area>> {
    let len = usize::from(reader.u16()?);
    at_most("masks", len, MAX_MASKS)?;
    let mut masks = base.map(|base| base.masks.to_vec()).unwrap_or_default();
    // An entry that no run fills is empty and hides what uses it.
    masks.resize(len, Area::default());
    let runs = usize::from(reader.u16()?);
    at_most("mask runs", runs, MAX_MASKS)?;
    for _ in 0..runs {
        let (first, count) = (usize::from(reader.u16()?), usize::from(reader.u16()?));
        let run = masks
            .get_mut(first..first + count)
            .ok_or(Error::Range("mask run"))?;
        for mask in run {
            *mask = Area::read(reader)?;
            mask.check_inside(window)?;
        }
    }
    Ok(masks)
}

fn read_copy(reader: &mut Reader<'_>, base: Option<Base<'_>>, list: &mut List) -> Result<()> {
    let from = long_count(reader)?;
    let count = long_count(reader)?;
    let (dx, dy) = (reader.i16()?.into(), reader.i16()?.into());
    at_most(
        "operations",
        list.ops.len().saturating_add(count),
        MAX_OPERATIONS,
    )?;
    let base = base.ok_or(Error::Missing {
        what: "base frame",
        id: 0,
    })?;
    let range = from..from.saturating_add(count);
    let (ops, index) = base
        .ops
        .get(range.clone())
        .zip(base.index.get(range))
        .ok_or(Error::Range("copy"))?;
    for (op, mask) in ops.iter().zip(index) {
        let clip = list.masks.get(usize::from(*mask)).ok_or(Error::Missing {
            what: "mask",
            id: (*mask).into(),
        })?;
        list.ops.push(Op {
            clip: *clip,
            group: op.group,
            paint: op.paint.moved(dx, dy).ok_or(Error::Range("copy"))?,
        });
        list.index.push(*mask);
    }
    Ok(())
}

fn long_count(reader: &mut Reader<'_>) -> Result<usize> {
    let count = reader.u32()?;
    usize::try_from(count).map_err(|_| Error::Range("count"))
}
