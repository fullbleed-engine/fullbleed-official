//! Draw static COLR layers over their empty Identity-H glyph. The original
//! text and ToUnicode mapping supply search/copy. Forms contain paths only.
use super::*;

pub(super) struct Forms<'a> {
    face: SfntFace<'a>,
    resources: BTreeMap<u16, Option<String>>,
}

impl<'a> Forms<'a> {
    pub(super) fn new(data: &'a [u8]) -> Option<Box<Self>> {
        let face = SfntFace::parse(data, 0).ok()?;
        face.table(*b"COLR")?;
        face.table(*b"CPAL")?;
        Some(Box::new(Self {
            face,
            resources: BTreeMap::new(),
        }))
    }

    // Only discard the color tables when every used glyph was fully
    // materialized. An ordinary blank space needs no separate form.
    pub(super) fn painted(&self, glyphs: &BTreeSet<u16>) -> bool {
        let space = self.face.glyph_index(u32::from(' '));
        !self.resources.is_empty()
            && glyphs.iter().all(|&gid| {
                matches!(self.resources.get(&gid), Some(Some(_)))
                    || (space == Some(GlyphId(gid))
                        && self.face.glyph_has_empty_truetype_program(GlyphId(gid)))
            })
    }
}

impl<'a, W: Write> PdfStreamWriter<'a, W> {
    fn color_form(&mut self, key: &str, gid: u16) -> io::Result<Option<String>> {
        let Some(forms) = self.fonts.get(key).and_then(|f| f.color.as_ref()) else {
            return Ok(None);
        };
        if let Some(name) = forms.resources.get(&gid) {
            return Ok(name.clone());
        }
        let name = if let Some(layers) = crate::sfnt::color::layers(&forms.face, gid) {
            let (id, _) = self.write_color_layers(&layers, false)?;
            let name = format!("ColorGlyph{id}");
            self.form_resources.push((name.clone(), id));
            Some(name)
        } else {
            None
        };
        if let Some(forms) = self.fonts.get_mut(key).and_then(|f| f.color.as_mut()) {
            forms.resources.insert(gid, name.clone());
        }
        Ok(name)
    }

    fn write_color_layers(
        &mut self,
        layers: &[crate::sfnt::color::Layer],
        inside_mask: bool,
    ) -> io::Result<(usize, [f32; 4])> {
        let mut program = String::new();
        let mut alpha_states = String::new();
        let mut objects = String::new();
        let mut bbox = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        let mut i = 0;
        while i < layers.len() {
            let layer = &layers[i];
            let (paint, rect, alpha, count) =
                if let Some(mask) = layer.mask.filter(|_| !inside_mask) {
                    let count = layers[i..]
                        .iter()
                        .take_while(|l| l.mask == Some(mask))
                        .count();
                    let (id, rect) = self.write_color_layers(&layers[i..i + count], true)?;
                    objects.push_str(&format!("/M{id} {id} 0 R "));
                    (format!("/M{id} Do\n"), rect, mask.alpha, count)
                } else {
                    let (path, rect, _) = glyph_outline_program(&layer.outline, 0);
                    (
                        color_to_pdf_fill(layer.color, self.options.color_space) + &path,
                        rect,
                        layer.alpha,
                        1,
                    )
                };
            bbox[0] = bbox[0].min(rect[0]);
            bbox[1] = bbox[1].min(rect[1]);
            bbox[2] = bbox[2].max(rect[2]);
            bbox[3] = bbox[3].max(rect[3]);
            if alpha < 1. {
                alpha_states.push_str(&format!("/A{i} << /Type /ExtGState /ca {} >> ", fmt(alpha)));
                program.push_str(&format!("q\n/A{i} gs\n{paint}Q\n"));
            } else {
                program.push_str(&paint);
            }
            i += count;
        }
        let id = self.alloc_ids(1);
        let mut resources = String::new();
        if !alpha_states.is_empty() {
            resources.push_str(&format!("/ExtGState << {alpha_states}>>"));
        }
        if !objects.is_empty() {
            resources.push_str(&format!("/XObject << {objects}>>"));
        }
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Group << /S /Transparency /I true >> /Resources << {resources} >>",
            fmt(bbox[0]),
            fmt(bbox[1]),
            fmt(bbox[2]),
            fmt(bbox[3])
        );
        self.write_content_stream_object(id, &dict, program.as_bytes())?;
        Ok((id, bbox))
    }

    pub(super) fn paint_color_text(
        &mut self,
        out: &mut String,
        key: &str,
        name: &str,
        text: &str,
        size: Pt,
        x: Pt,
        page_height: Pt,
        placement: CompiledFlowTextPlacement,
    ) -> io::Result<()> {
        let Some(registry) = self.registry else {
            return Ok(());
        };
        let Ok(plan) = text_paint_plan(registry, &self.options, name, text) else {
            return Ok(());
        };
        let (a, b, c, d, y) = match placement {
            CompiledFlowTextPlacement::Normal { y } => (1., 0., 0., 1., page_height - y - size),
            CompiledFlowTextPlacement::Transformed {
                y,
                m00,
                m01,
                m10,
                m11,
            } => (m00, m01, m10, m11, y),
        };
        let mut active = false;
        for glyph in plan.glyphs {
            let Some(form) = self.color_form(key, glyph.gid)? else {
                continue;
            };
            if !active {
                out.push_str(&format!(
                    "q\n{} {} {} {} {} {} cm\n",
                    fmt(a),
                    fmt(b),
                    fmt(c),
                    fmt(d),
                    fmt_pt(x),
                    fmt_pt(y)
                ));
                active = true;
            }
            // TextPaintPlan uses 100,000 units per PDF width unit, and
            // glyph_outline_program uses 1,000 units per em with y down.
            let scale = size.to_milli_i64();
            let dx = glyph.x as f64 * scale as f64 / 100_000_000_000.;
            out.push_str(&format!(
                "q\n{} 0 0 {} {} 0 cm\n/{form} Do\nQ\n",
                format_fixed(scale, 6),
                format_fixed(-scale, 6),
                fmt_pdf_f64(dx, 6)
            ));
        }
        if active {
            out.push_str("Q\n");
        }
        Ok(())
    }
}
