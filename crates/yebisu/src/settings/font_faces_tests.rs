//! The bundled terminal faces draw what the painter asks for: a face that is
//! regular in all but name would make bold text look normal (issue #1012).
use gpui::FontWeight;
use std::path::Path;

/// One TrueType file, read only as far as these checks need.
struct Face(Vec<u8>);

impl Face {
    fn bundled(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/SauceCodePro")
            .join(format!("SauceCodeProNerdFontMono-{name}.ttf"));
        Self(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
    }

    fn u16(&self, at: usize) -> usize {
        usize::from(u16::from_be_bytes([self.0[at], self.0[at + 1]]))
    }

    fn i16(&self, at: usize) -> i64 {
        i64::from(i16::from_be_bytes([self.0[at], self.0[at + 1]]))
    }

    fn u32(&self, at: usize) -> usize {
        self.u16(at) << 16 | self.u16(at + 2)
    }

    /// Where a table starts.
    fn table(&self, tag: &[u8; 4]) -> Option<usize> {
        (0..self.u16(4))
            .map(|index| 12 + 16 * index)
            .find(|&record| &self.0[record..record + 4] == tag)
            .map(|record| self.u32(record + 8))
    }

    fn need(&self, tag: &[u8; 4]) -> usize {
        self.table(tag)
            .unwrap_or_else(|| panic!("no {} table", String::from_utf8_lossy(tag)))
    }

    fn weight(&self) -> usize {
        self.u16(self.need(b"OS/2") + 4)
    }

    /// The glyph of a character of the basic plane (cmap format 4).
    fn glyph(&self, c: u16) -> usize {
        let cmap = self.need(b"cmap");
        let table = (0..self.u16(cmap + 2))
            .map(|index| cmap + self.u32(cmap + 8 + 8 * index))
            .find(|&table| self.u16(table) == 4)
            .unwrap_or_else(|| panic!("no format 4 cmap"));
        let (c, twice) = (usize::from(c), self.u16(table + 6));
        let ends = table + 14;
        let starts = ends + twice + 2;
        let segment = (0..twice)
            .step_by(2)
            .find(|&at| self.u16(ends + at) >= c)
            .unwrap_or_else(|| panic!("{c} is past the cmap"));
        let start = self.u16(starts + segment);
        assert!(start <= c, "{c} has no glyph");
        let delta = self.u16(starts + twice + segment);
        let range = starts + 2 * twice + segment;
        let glyph = match self.u16(range) {
            0 => c,
            offset => self.u16(range + offset + 2 * (c - start)),
        };
        (glyph + delta) & 0xffff
    }

    fn advance(&self, glyph: usize) -> usize {
        let last = self.u16(self.need(b"hhea") + 34) - 1;
        self.u16(self.need(b"hmtx") + 4 * glyph.min(last))
    }

    /// Twice the area the glyph's points enclose, in font units.
    fn ink(&self, glyph: usize) -> i64 {
        let loca = self.need(b"loca");
        let at = match self.u16(self.need(b"head") + 50) {
            0 => 2 * self.u16(loca + 2 * glyph),
            _ => self.u32(loca + 4 * glyph),
        } + self.need(b"glyf");
        let contours = usize::try_from(self.i16(at)).unwrap_or_else(|_| panic!("composite"));
        let ends: Vec<_> = (0..contours).map(|n| self.u16(at + 10 + 2 * n)).collect();
        let count = ends.last().map_or(0, |last| last + 1);
        let code = at + 10 + 2 * contours;
        let mut next = code + 2 + self.u16(code);
        let mut flags = Vec::with_capacity(count);
        while flags.len() < count {
            let flag = self.0[next];
            next += 1;
            let mut times = 1;
            if flag & 8 != 0 {
                times += usize::from(self.0[next]);
                next += 1;
            }
            flags.extend(std::iter::repeat_n(flag, times));
        }
        let mut side = |short: u8, same: u8| {
            let mut value = 0;
            flags
                .iter()
                .map(|flag| {
                    if flag & short != 0 {
                        let step = i64::from(self.0[next]);
                        next += 1;
                        value += if flag & same != 0 { step } else { -step };
                    } else if flag & same == 0 {
                        value += self.i16(next);
                        next += 2;
                    }
                    value
                })
                .collect::<Vec<_>>()
        };
        let (xs, ys) = (side(2, 16), side(4, 32));
        let mut first = 0;
        let mut area = 0;
        for end in ends {
            for n in first..=end {
                let m = if n == end { first } else { n + 1 };
                area += xs[n] * ys[m] - xs[m] * ys[n];
            }
            first = end + 1;
        }
        area.abs()
    }
}

#[test]
fn issue_1012_the_bundled_bold_faces_are_static_and_heavier() {
    let regular = FontWeight::NORMAL;
    let bold = crate::theme::bold_font_weight(regular);
    for (light, heavy) in [("Regular", "Bold"), ("Italic", "BoldItalic")] {
        let faces = [(light, regular), (heavy, bold)].map(|(name, weight)| {
            let face = Face::bundled(name);
            // A variable face draws its default weight where the text system
            // does not set the axis, which was the report's cause.
            assert!(face.table(b"fvar").is_none(), "{name} is variable");
            assert_eq!(face.weight() as f32, weight.0, "{name}");
            face
        });
        for letter in ["m", "b", "o"] {
            let code = u16::from(letter.as_bytes()[0]);
            let [light, heavy] = faces.each_ref().map(|face| {
                let glyph = face.glyph(code);
                (face.advance(glyph), face.ink(glyph))
            });
            assert_eq!(light.0, heavy.0, "{letter} leaves its cell");
            assert!(light.1 > 0, "{letter} has an outline");
            assert!(
                heavy.1 * 100 > light.1 * 115,
                "{letter}: bold {} is hardly heavier than {}",
                heavy.1,
                light.1
            );
        }
    }
}
