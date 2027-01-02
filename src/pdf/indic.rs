//! Keep the authored spelling independent of the visible glyph IDs.
//! ActualText still carries the complete run for readers that support it.
use super::{GlyphSources, SfntFace};
use crate::text_shape::ShapedGlyph;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Spellings {
    pub(super) glyph_count: u16,
    pub(super) by_offset: BTreeMap<u32, String>,
}

impl GlyphSources {
    // Identity-H uses the glyph ID as its usual PDF character code. When two
    // positions use it for different text, reserve an extra CID above maxp's
    // glyph namespace. These are document codes, never new font outlines.
    pub(super) fn code_for(&mut self, glyph: &ShapedGlyph, run: &Spellings) -> u16 {
        let gid = glyph.glyph_id;
        let Some(value) = run.by_offset.get(&glyph.source_offset) else {
            return gid;
        };
        if run.glyph_count == 0 || gid >= run.glyph_count || self.direct.get(&gid) == Some(value) {
            return gid;
        }
        let key = (gid, value.clone());
        if let Some(&cid) = self.aliases.get(&key) {
            return cid;
        }
        // If the two-byte namespace fills up, retain the original paint
        // code and its ActualText. Never wrap into an existing character.
        let Ok(cid) = u16::try_from(usize::from(run.glyph_count) + self.aliases.len()) else {
            return gid;
        };
        self.aliases.insert(key, cid);
        cid
    }

    pub(super) fn cid_to_gid(&self) -> Option<Vec<u8>> {
        let last = self.aliases.values().max()?;
        let last = self
            .direct
            .keys()
            .chain(self.components.keys())
            .fold(last, std::cmp::max);
        let mut bytes = vec![0; 2 * (usize::from(*last) + 1)];
        let mut set = |cid: u16, gid: u16| {
            let i = 2 * usize::from(cid);
            bytes[i..i + 2].copy_from_slice(&gid.to_be_bytes());
        };
        for &gid in self.direct.keys().chain(self.components.keys()) {
            set(gid, gid);
        }
        for (&(gid, _), &code) in &self.aliases {
            set(code, gid);
        }
        Some(bytes)
    }
}

// An independent vowel such as ई may be split into two outlines for
// shaping. Reuse its original composite only if it paints precisely those
// two glyphs in the shaped positions. Contextual alternates stay intact.
fn original_pair(face: &SfntFace<'_>, a: ShapedGlyph, b: ShapedGlyph) -> Option<ShapedGlyph> {
    if a.glyph_id == 0
        || b.glyph_id == 0
        || a.source_offset != b.source_offset
        || a.cluster != b.cluster
        || a.codepoint != b.codepoint
        || !matches!(a.codepoint, 0x0900..=0x097f)
        || a.y_advance != 0
        || b.y_advance != 0
    {
        return None;
    }
    let id = face.glyph_index(a.codepoint)?;
    let [(g1, x1, y1), (g2, x2, y2)] = face.translated_pair(id)?;
    let x = a.x_offset.checked_sub(i32::from(x1))?;
    let y = a.y_offset.checked_sub(i32::from(y1))?;
    if a.glyph_id != g1
        || b.glyph_id != g2
        || x.checked_add(i32::from(x2))? != a.x_advance.checked_add(b.x_offset)?
        || y.checked_add(i32::from(y2))? != b.y_offset
    {
        return None;
    }
    Some(ShapedGlyph {
        glyph_id: id.0,
        x_advance: a.x_advance.checked_add(b.x_advance)?,
        x_offset: x,
        y_offset: y,
        ..a
    })
}

pub(super) fn recompose(face: &SfntFace<'_>, glyphs: &mut Vec<ShapedGlyph>) {
    let (mut read, mut write) = (0, 0);
    while read < glyphs.len() {
        let a = glyphs[read];
        let pair = glyphs
            .get(read + 1)
            .and_then(|&b| original_pair(face, a, b));
        glyphs[write] = pair.unwrap_or(a);
        read += if pair.is_some() { 2 } else { 1 };
        write += 1;
    }
    glyphs.truncate(write);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTO: &[u8] = include_bytes!("../../python/fullbleed_assets/fonts/NotoSans-Regular.ttf");

    #[test]
    fn composite_requires_the_same_outlines_and_positions() {
        let face = SfntFace::parse(NOTO, 0).unwrap();
        let source = crate::text_shape::shape(NOTO, "ई").unwrap();
        let [a, b] = source.glyphs[..] else {
            panic!("expected a decomposed vowel")
        };
        let parent = original_pair(&face, a, b).unwrap();
        assert_eq!(parent.glyph_id, face.glyph_index('ई' as u32).unwrap().0);
        assert_eq!(parent.x_advance, a.x_advance + b.x_advance);
        for different in [
            ShapedGlyph {
                glyph_id: b.glyph_id + 1,
                ..b
            },
            ShapedGlyph {
                x_offset: b.x_offset + 1,
                ..b
            },
            ShapedGlyph {
                y_offset: b.y_offset - 1,
                ..b
            },
            ShapedGlyph {
                source_offset: b.source_offset + 3,
                ..b
            },
        ] {
            assert_eq!(original_pair(&face, a, different), None);
        }
    }

    #[test]
    fn aliases_reuse_codes_without_wrapping_at_the_end_of_the_cid_space() {
        let mut sources = GlyphSources::default();
        let glyph = crate::text_shape::shape(NOTO, "आ").unwrap().glyphs[0];
        let gid = glyph.glyph_id;
        let mut spellings = Spellings {
            glyph_count: u16::MAX,
            by_offset: BTreeMap::from([(0, "ओ".to_owned())]),
        };
        sources.direct.insert(gid, "आ".to_owned());
        assert!(sources.cid_to_gid().is_none());
        for _ in 0..2 {
            assert_eq!(sources.code_for(&glyph, &spellings), u16::MAX);
        }
        spellings.by_offset.insert(0, "औ".to_owned());
        assert_eq!(sources.code_for(&glyph, &spellings), gid);
        let bytes = sources.cid_to_gid().unwrap();
        for cid in [gid, u16::MAX] {
            let i = usize::from(cid) * 2;
            assert_eq!(bytes[i..i + 2], gid.to_be_bytes());
        }
        assert_eq!(sources.aliases.len(), 1);
    }
}
