//! Static COLR/CPAL outlines for glyphs with an empty monochrome program.
//! Resolve every layer before returning any paint. A partially supported
//! emoji (for example, a face without its gradient) would be misleading.
//! See https://learn.microsoft.com/typography/opentype/spec/colr

use super::{Face, GlyphId, checked_slice, read_i16, read_i32, read_u16, read_u24, read_u32};
use crate::font::{GlyphOutlineCommand, RegisteredGlyphOutline};
use crate::types::Color;

/// One source-in group with a spatially uniform backdrop. The group
/// is composited at this opacity once, including at overlaps.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Mask {
    first: usize,
    pub(crate) alpha: f32,
    pub(crate) bounds: [f32; 4],
}

pub(crate) struct Layer {
    pub(crate) mask: Option<Mask>,
    pub(crate) outline: RegisteredGlyphOutline,
    pub(crate) color: Color,
    pub(crate) alpha: f32,
}

type Matrix = [f32; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];
const MAX_LAYERS: usize = 256;
const MAX_COMMANDS: usize = 32768;

fn concat([a, b, c, d, e, f]: Matrix, [u, v, w, x, y, z]: Matrix) -> Matrix {
    [
        a * u + c * v,
        b * u + d * v,
        a * w + c * x,
        b * w + d * x,
        a * y + c * z + e,
        b * y + d * z + f,
    ]
}

fn offset(data: &[u8], n: u32) -> Option<&[u8]> {
    (n != 0).then_some(())?;
    data.get(usize::try_from(n).ok()?..)
}

fn child(paint: &[u8], field: usize) -> Option<&[u8]> {
    offset(paint, read_u24(paint, field)?)
}

fn records(data: &[u8], start: usize, n: u32, stride: usize) -> Option<&[u8]> {
    checked_slice(data, start, usize::try_from(n).ok()?.checked_mul(stride)?)
}

// Both base glyph lists and clip records are ordered by starting glyph ID.
fn record_at_or_before(records: &[u8], size: usize, gid: u16) -> Option<&[u8]> {
    let mut lo = 0;
    let mut hi = records.len() / size;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if read_u16(records, mid * size)? <= gid {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    checked_slice(records, lo.checked_sub(1)? * size, size)
}

fn palette(cpal: &[u8], index: u16) -> Option<(Color, f32)> {
    // Palette zero is the default. 0xffff requests a foreground brush,
    // which cannot be baked into a reusable, fixed-color form.
    if read_u16(cpal, 0)? > 1 || read_u16(cpal, 4)? == 0 || index >= read_u16(cpal, 2)? {
        return None;
    }
    let entry = read_u16(cpal, 12)?.checked_add(index)?;
    if entry >= read_u16(cpal, 6)? {
        return None;
    }
    let colors = offset(cpal, read_u32(cpal, 8)?)?;
    let bgra = checked_slice(colors, usize::from(entry) * 4, 4)?;
    let c = |i: usize| f32::from(bgra[i]) / 255.;
    Some((Color::rgb(c(2), c(1), c(0)), c(3)))
}

fn frac(data: &[u8], i: usize) -> Option<f32> {
    Some(f32::from(read_i16(data, i)?) / 16384.)
}

fn transform(paint: &[u8]) -> Option<Matrix> {
    match *paint.first()? {
        12 => {
            let m = child(paint, 4)?;
            let fixed = |i| Some(read_i32(m, i)? as f32 / 65536.);
            Some([
                fixed(0)?,
                fixed(4)?,
                fixed(8)?,
                fixed(12)?,
                fixed(16)?,
                fixed(20)?,
            ])
        }
        14 => Some([
            1.,
            0.,
            0.,
            1.,
            f32::from(read_i16(paint, 4)?),
            f32::from(read_i16(paint, 6)?),
        ]),
        16 | 18 => {
            let (x, y) = (frac(paint, 4)?, frac(paint, 6)?);
            let (cx, cy) = if paint[0] == 18 {
                (
                    f32::from(read_i16(paint, 8)?),
                    f32::from(read_i16(paint, 10)?),
                )
            } else {
                (0., 0.)
            };
            Some([x, 0., 0., y, cx * (1. - x), cy * (1. - y)])
        }
        _ => None,
    }
}

// Decline a clip which would require intersecting an outline. Checking
// control points as well as endpoints bounds the complete Bezier curve.
fn clip_box(colr: &[u8], gid: u16) -> Option<[f32; 4]> {
    let unbounded = [-65536., -65536., 65536., 65536.];
    let pos = read_u32(colr, 22)?;
    if pos == 0 {
        return Some(unbounded);
    }
    let clips = offset(colr, pos)?;
    if clips.first() != Some(&1) {
        return None;
    }
    let records = records(clips, 5, read_u32(clips, 1)?, 7)?;
    let Some(r) = record_at_or_before(records, 7, gid) else {
        return Some(unbounded);
    };
    if gid > read_u16(r, 2)? {
        return Some(unbounded);
    }
    let bounds = offset(clips, read_u24(r, 4)?)?;
    if bounds.first() != Some(&1) {
        return None;
    }
    let value = |i| read_i16(bounds, i).map(f32::from);
    Some([value(1)?, value(3)?, value(5)?, value(7)?])
}

struct Painter<'a> {
    face: &'a Face<'a>,
    colr: &'a [u8],
    cpal: &'a [u8],
    clip: [f32; 4],
    layers: Vec<Layer>,
    nodes_left: usize,
    commands_left: usize,
}

impl Painter<'_> {
    fn layer(
        &mut self,
        gid: u16,
        index: u16,
        opacity: f32,
        [a, b, c, d, e, f]: Matrix,
    ) -> Option<()> {
        if self.layers.len() >= MAX_LAYERS {
            return None;
        }
        let (color, alpha) = palette(self.cpal, index)?;
        let mut outline = RegisteredGlyphOutline::from_face(self.face, gid)?;
        self.commands_left = self.commands_left.checked_sub(outline.commands.len())?;
        let [left, bottom, right, top] = self.clip;
        let map = |x: &mut f32, y: &mut f32| {
            (*x, *y) = (a * *x + c * *y + e, b * *x + d * *y + f);
            ((left..=right).contains(x) && (bottom..=top).contains(y)).then_some(())
        };
        use GlyphOutlineCommand::*;
        for cmd in &mut outline.commands {
            match cmd {
                MoveTo(x, y) | LineTo(x, y) => map(x, y)?,
                QuadTo(u, v, x, y) => {
                    map(u, v)?;
                    map(x, y)?;
                }
                CurveTo(..) => return None, // TrueType outlines are quadratic.
                Close => {}
            }
        }
        self.layers.push(Layer {
            mask: None,
            outline,
            color,
            alpha: alpha * opacity.clamp(0., 1.),
        });
        Some(())
    }

    fn v0(&mut self, gid: u16) -> Option<()> {
        let list = offset(self.colr, read_u32(self.colr, 4)?)?;
        let bases = records(list, 0, u32::from(read_u16(self.colr, 2)?), 6)?;
        let r = record_at_or_before(bases, 6, gid)?;
        if read_u16(r, 0)? != gid {
            return None;
        }
        let all = offset(self.colr, read_u32(self.colr, 8)?)?;
        let all = records(all, 0, u32::from(read_u16(self.colr, 12)?), 4)?;
        let first = usize::from(read_u16(r, 2)?);
        for row in records(all, first * 4, u32::from(read_u16(r, 4)?), 4)?.chunks_exact(4) {
            self.layer(read_u16(row, 0)?, read_u16(row, 2)?, 1., IDENTITY)?;
        }
        Some(())
    }

    fn v1(&mut self, gid: u16) -> Option<()> {
        let pos = read_u32(self.colr, 14)?;
        if pos != 0 {
            let list = offset(self.colr, pos)?;
            let bases = records(list, 4, read_u32(list, 0)?, 6)?;
            if let Some(r) = record_at_or_before(bases, 6, gid) {
                if read_u16(r, 0)? == gid {
                    self.clip = clip_box(self.colr, gid)?;
                    return self.paint(offset(list, read_u32(r, 2)?)?, IDENTITY, 0);
                }
            }
        }
        self.v0(gid)
    }

    fn paint(&mut self, p: &[u8], m: Matrix, depth: u8) -> Option<()> {
        // The graph may share nodes. Bound total visits as well as nesting.
        self.nodes_left = self.nodes_left.checked_sub(1)?;
        if depth >= 32 {
            return None;
        }
        match *p.first()? {
            1 => {
                let list = offset(self.colr, read_u32(self.colr, 18)?)?;
                let indices = records(list, 4, read_u32(list, 0)?, 4)?;
                let start = usize::try_from(read_u32(p, 2)?).ok()?.checked_mul(4)?;
                let layers = records(indices, start, u32::from(*p.get(1)?), 4)?;
                for raw in layers.chunks_exact(4) {
                    self.paint(offset(list, read_u32(raw, 0)?)?, m, depth + 1)?;
                }
            }
            10 => {
                let fill = child(p, 1)?;
                if fill.first() != Some(&2) {
                    return None;
                }
                self.layer(read_u16(p, 4)?, read_u16(fill, 1)?, frac(fill, 3)?, m)?;
            }
            32 if p.get(4) == Some(&5) => {
                // SRC_IN with a solid backdrop depends only on its alpha.
                // Reject nested masks and all other compositing operations.
                let backdrop = child(p, 5)?;
                if backdrop.first() != Some(&2) {
                    return None;
                }
                let (_, alpha) = palette(self.cpal, read_u16(backdrop, 1)?)?;
                let alpha = alpha * frac(backdrop, 3)?.clamp(0., 1.);
                let first = self.layers.len();
                self.paint(child(p, 1)?, m, depth + 1)?;
                let group = self.layers.get_mut(first..)?;
                if group.is_empty() || group.iter().any(|layer| layer.mask.is_some()) {
                    return None;
                }
                let mut bounds = [
                    f32::INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                ];
                let mut include = |x: f32, y: f32| {
                    bounds[0] = bounds[0].min(x);
                    bounds[1] = bounds[1].min(y);
                    bounds[2] = bounds[2].max(x);
                    bounds[3] = bounds[3].max(y);
                };
                use GlyphOutlineCommand::*;
                for layer in group.iter() {
                    for cmd in &layer.outline.commands {
                        match *cmd {
                            MoveTo(x, y) | LineTo(x, y) => include(x, y),
                            QuadTo(u, v, x, y) => {
                                include(u, v);
                                include(x, y);
                            }
                            CurveTo(..) => return None,
                            Close => {}
                        }
                    }
                }
                for layer in group {
                    layer.mask = Some(Mask {
                        first,
                        alpha,
                        bounds,
                    });
                }
            }
            12 | 14 | 16 | 18 => self.paint(child(p, 1)?, concat(m, transform(p)?), depth + 1)?,
            _ => return None,
        }
        Some(())
    }
}

pub(crate) fn layers(face: &Face<'_>, gid: u16) -> Option<Vec<Layer>> {
    let colr = face.table(*b"COLR")?;
    if gid == 0 || !face.glyph_has_empty_truetype_program(GlyphId(gid)) {
        return None;
    }
    let mut painter = Painter {
        face,
        colr,
        cpal: face.table(*b"CPAL")?,
        clip: [-65536., -65536., 65536., 65536.],
        layers: Vec::new(),
        nodes_left: 1024,
        commands_left: MAX_COMMANDS,
    };
    match read_u16(colr, 0)? {
        0 => painter.v0(gid)?,
        1 => painter.v1(gid)?,
        _ => return None,
    }
    painter
        .layers
        .iter()
        .any(|l| l.alpha > 0.)
        .then_some(painter.layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARS: &[u8] =
        include_bytes!("../../tests/fixtures/color-glyph/FullbleedBars-Regular.ttf");

    #[test]
    fn color_glyph_paint_is_all_or_nothing() {
        let face = Face::parse(BARS, 0).unwrap();
        let glyph = |c: char| face.glyph_index(c.into()).unwrap().0;
        let a = layers(&face, glyph('A')).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].color.r, 1.);
        assert_eq!(a[1].color.b, 1.);
        assert_eq!(a[1].alpha, 0.5);
        let b = layers(&face, glyph('B')).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].alpha, 1.);
        let d = layers(&face, glyph('D')).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].mask.unwrap().alpha, 0.5);
        assert!(d[0].mask == d[1].mask);
        assert!(layers(&face, glyph('X')).is_none());
        assert!(layers(&face, glyph('C')).is_none());
        assert!(layers(&face, 0).is_none());
    }

    #[test]
    fn color_glyph_declines_truncated_tables_and_clipped_paint() {
        let face = Face::parse(BARS, 0).unwrap();
        let gid = face.glyph_index(u32::from('A')).unwrap().0;
        let colr = face.table(*b"COLR").unwrap();
        for tag in [*b"COLR", *b"CPAL"] {
            let mut truncated = face.clone();
            let table = truncated.tables.iter_mut().find(|t| t.tag == tag).unwrap();
            table.data = &table.data[..6];
            assert!(layers(&truncated, gid).is_none());
        }
        let mut changed = colr.to_vec();
        let start = read_u32(colr, 22).unwrap() as usize;
        let rect = start + read_u24(colr, start + 9).unwrap() as usize;
        changed[rect + 5..rect + 7].copy_from_slice(&700i16.to_be_bytes());
        let mut clipped = face.clone();
        clipped
            .tables
            .iter_mut()
            .find(|t| t.tag == *b"COLR")
            .unwrap()
            .data = &changed;
        assert!(layers(&clipped, gid).is_none());
    }
}
