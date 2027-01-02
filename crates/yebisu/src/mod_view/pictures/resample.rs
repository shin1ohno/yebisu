//! Pixels at the size they are drawn. GPUI samples a texture linearly: an
//! enlarged pixel gets grey edges, and in a shrunk picture some thin lines
//! fall between the samples.

/// What part of a picture drawn `width` by `height` device pixels is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fit {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The wanted part's place and size, inside the whole.
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

impl Fit {
    /// The pixels of the wanted part.
    pub(crate) fn pixels(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }
}

/// The source pixels one drawn pixel takes, with how much of each.
struct Take {
    first: usize,
    shares: Vec<f32>,
}

/// `source` is `sw` by `sh` pixels of four bytes, alpha last. A side that
/// shrinks takes the average of what each drawn pixel covers, so a thin line
/// keeps its darkness wherever it falls. One that grows takes the nearest
/// pixel. `None` when the sizes do not belong together.
pub(crate) fn resample(source: &[u8], sw: u32, sh: u32, fit: Fit) -> Option<Vec<u8>> {
    let (width, height) = (sw as usize, sh as usize);
    let right = fit.x.checked_add(fit.w)?;
    let bottom = fit.y.checked_add(fit.h)?;
    let whole = right <= fit.width && bottom <= fit.height && width * height > 0;
    if !whole || source.len() != width * height * 4 {
        return None;
    }
    let columns = takes(fit.x..right, fit.width, sw);
    let rows = takes(fit.y..bottom, fit.height, sh);
    let mut out = Vec::with_capacity(fit.w as usize * fit.h as usize * 4);
    let mut line = vec![0_f32; columns.len() * 4];
    for row in rows {
        line.fill(0.);
        for (y, share) in (row.first..).zip(row.shares) {
            let start = y * width * 4;
            add(
                source.get(start..start + width * 4)?,
                &columns,
                share,
                &mut line,
            );
        }
        for pixel in line.as_chunks::<4>().0 {
            let [a, b, c, alpha] = *pixel;
            // The colours are weighted by alpha, so what is clear adds none.
            let plain = |channel: f32| (channel / alpha.max(f32::EPSILON) * 255.).round() as u8;
            out.extend([plain(a), plain(b), plain(c), (alpha * 255.).round() as u8]);
        }
    }
    Some(out)
}

fn add(row: &[u8], columns: &[Take], share: f32, line: &mut [f32]) {
    let pixels = row.as_chunks::<4>().0;
    for (take, sum) in columns.iter().zip(line.as_chunks_mut::<4>().0) {
        for (pixel, part) in pixels.iter().skip(take.first).zip(&take.shares) {
            let alpha = f32::from(pixel[3]) / 255. * part * share;
            for (sum, channel) in sum.iter_mut().zip(pixel.iter().take(3)) {
                *sum += f32::from(*channel) / 255. * alpha;
            }
            sum[3] += alpha;
        }
    }
}

/// For each of the drawn pixels `wanted`, of `drawn` over the whole side,
/// what it takes of the side's `source` pixels.
fn takes(wanted: std::ops::Range<u32>, drawn: u32, source: u32) -> Vec<Take> {
    let scale = f64::from(source) / f64::from(drawn);
    let last = source as usize - 1;
    wanted
        .map(|at| {
            if scale <= 1. {
                let middle = (f64::from(at) + 0.5) * scale;
                return Take {
                    first: (middle as usize).min(last),
                    shares: vec![1.],
                };
            }
            let (start, end) = (f64::from(at) * scale, f64::from(at + 1) * scale);
            let first = (start as usize).min(last);
            let until = (end.ceil() as usize).clamp(first + 1, last + 1);
            let shares = (first..until)
                .map(|pixel| {
                    let covered = end.min(pixel as f64 + 1.) - start.max(pixel as f64);
                    (covered.max(0.) / scale) as f32
                })
                .collect();
            Take { first, shares }
        })
        .collect()
}
