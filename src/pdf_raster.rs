use crate::canvas::{Command, Document, Page};
use crate::error::FullBleedError;
use crate::font::FontRegistry;
use crate::pdf_native::content::{Content, Operation};
use crate::pdf_native::{
    Dictionary as LoDictionary, Document as LoDocument, Error as PdfError, Object as LoObject,
    ObjectId, Result as PdfResult, Stream as LoStream,
};
use crate::raster;
use crate::sfnt::Face;
use crate::types::{Color, Pt, Size};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

mod forms;
mod shading;

#[derive(Clone, Copy, Debug)]
struct Matrix {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Matrix {
    fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    fn from_operands(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Self {
        Self { a, b, c, d, e, f }
    }

    fn translation(tx: f32, ty: f32) -> Self {
        Self::from_operands(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    fn concat(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    // Canvas commands encode the two axes in top-down coordinates. Undo that
    // convention here so the rasterizer receives the original PDF matrix.
    fn concat_command(self) -> Command {
        Command::ConcatMatrix {
            a: self.a,
            b: -self.b,
            c: -self.c,
            d: self.d,
            e: Pt::from_f32(self.e),
            f: Pt::from_f32(-self.f),
        }
    }
}

#[derive(Clone, Default)]
struct PdfFontResource {
    font_name: String,
    raster_font_name: Option<String>,
    to_unicode: PdfToUnicodeMap,
    embedded_font: Option<Arc<Vec<u8>>>,
    metrics: PdfFontMetrics,
    code_to_gid: PdfCodeToGlyphMap,
    generated_type3: bool,
    synthetic_bold_millionths: u32,
}

#[derive(Clone, Default)]
struct PdfToUnicodeMap {
    direct: HashMap<(u8, u32), String>,
    ranges: Vec<PdfUnicodeRange>,
}

#[derive(Clone)]
struct PdfUnicodeRange {
    code_len: u8,
    start: u32,
    end: u32,
    target: PdfUnicodeRangeTarget,
}

#[derive(Clone)]
enum PdfUnicodeRangeTarget {
    Sequential(Vec<u16>),
    Array(Vec<String>),
}

impl PdfToUnicodeMap {
    fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.ranges.is_empty()
    }

    fn has_multibyte_codes(&self) -> bool {
        self.direct.keys().any(|(length, _)| *length > 1)
            || self.ranges.iter().any(|range| range.code_len > 1)
    }

    fn insert(&mut self, code_len: u8, code: u32, text: String) {
        if (1..=4).contains(&code_len) {
            self.direct.insert((code_len, code), text);
        }
    }

    fn get(&self, code_len: u8, code: u32) -> Option<String> {
        if let Some(text) = self.direct.get(&(code_len, code)) {
            return Some(text.clone());
        }
        for range in self.ranges.iter().rev() {
            if range.code_len != code_len || code < range.start || code > range.end {
                continue;
            }
            let offset = code - range.start;
            return match &range.target {
                PdfUnicodeRangeTarget::Sequential(base) => {
                    let mut units = base.clone();
                    let last = units.last_mut()?;
                    *last = last.wrapping_add(offset as u16);
                    Some(String::from_utf16_lossy(&units))
                }
                PdfUnicodeRangeTarget::Array(values) => values.get(offset as usize).cloned(),
            };
        }
        None
    }

    fn get_u16(&self, code: u16, encoding: PdfCharCodeWidthEncoding) -> Option<String> {
        let length = match encoding {
            PdfCharCodeWidthEncoding::SingleByte => 1,
            PdfCharCodeWidthEncoding::TwoByteBigEndian => 2,
        };
        self.get(length, u32::from(code))
            .or_else(|| self.get(1, u32::from(code)))
            .or_else(|| self.get(2, u32::from(code)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfCharCodeWidthEncoding {
    SingleByte,
    TwoByteBigEndian,
}

impl Default for PdfCharCodeWidthEncoding {
    fn default() -> Self {
        Self::SingleByte
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfSingleByteTextEncoding {
    Standard,
    MacRoman,
    MacExpert,
    WinAnsi,
    PdfDoc,
}

impl Default for PdfSingleByteTextEncoding {
    fn default() -> Self {
        Self::Standard
    }
}

impl PdfSingleByteTextEncoding {
    fn from_pdf_name(name: &[u8]) -> Option<Self> {
        match name {
            b"StandardEncoding" => Some(Self::Standard),
            b"MacRomanEncoding" => Some(Self::MacRoman),
            b"MacExpertEncoding" => Some(Self::MacExpert),
            b"WinAnsiEncoding" => Some(Self::WinAnsi),
            b"PDFDocEncoding" => Some(Self::PdfDoc),
            _ => None,
        }
    }

    fn decode_byte(self, byte: u8) -> Option<char> {
        match self {
            Self::Standard => crate::pdf_encodings::standard_encoding_byte(byte),
            Self::MacRoman => crate::pdf_encodings::mac_roman_encoding_byte(byte),
            Self::MacExpert => crate::pdf_encodings::mac_expert_encoding_byte(byte),
            Self::WinAnsi => crate::pdf_encodings::win_ansi_encoding_byte(byte),
            Self::PdfDoc => crate::pdf_encodings::pdf_doc_encoding_byte(byte),
        }
    }
}

#[derive(Clone, Default)]
struct PdfFontMetrics {
    default_width: f32,
    widths: HashMap<u16, f32>,
    code_encoding: PdfCharCodeWidthEncoding,
    single_byte_text_encoding: PdfSingleByteTextEncoding,
    single_byte_code_map: HashMap<u8, String>,
    standard14: bool,
}

#[derive(Clone, Default)]
enum PdfCodeToGlyphMap {
    #[default]
    None,
    Identity,
    Table(Vec<u16>),
    Mapped(HashMap<u16, u16>),
}

#[derive(Clone, Default)]
struct PdfResources {
    fonts: HashMap<String, PdfFontResource>,
    xobjects: HashMap<String, ObjectId>,
    extgstates: HashMap<String, PdfExtGState>,
    color_spaces: HashMap<String, RasterColorSpace>,
    shadings: HashMap<String, LoObject>,
}

impl PdfResources {
    fn bind_generated_type3_fonts(&mut self) {
        if !self
            .fonts
            .values()
            .any(|f| f.generated_type3 && f.embedded_font.is_none())
        {
            return;
        }
        struct Source {
            name: String,
            data: Arc<Vec<u8>>,
            subset: Option<HashMap<u16, u16>>,
        }
        let mut sources: HashMap<String, Option<Source>> = HashMap::new();
        for font in self.fonts.values().filter(|font| !font.generated_type3) {
            let (Some(name), Some(data)) = (&font.raster_font_name, &font.embedded_font) else {
                continue;
            };
            let source = sources.entry(font.font_name.clone()).or_insert_with(|| {
                Some(Source {
                    name: name.clone(),
                    data: data.clone(),
                    subset: match &font.code_to_gid {
                        PdfCodeToGlyphMap::Mapped(map) => Some(map.clone()),
                        _ => None,
                    },
                })
            });
            if source
                .as_ref()
                .is_some_and(|existing| &existing.name != name)
            {
                // A logical name cannot identify one of multiple different programs.
                *source = None;
            }
        }
        for font in self.fonts.values_mut() {
            if font.generated_type3 && font.embedded_font.is_none() {
                if let Some(Some(source)) = sources.get(&font.font_name) {
                    font.raster_font_name = Some(source.name.clone());
                    font.embedded_font = Some(source.data.clone());
                    // Generated /gXXXX names carry original glyph IDs. For
                    // a compact CFF subset those are source character codes,
                    // not indices into the embedded program. Apply its map
                    // once when binding a generated font to its source.
                    if let (Some(map), PdfCodeToGlyphMap::Table(codes)) =
                        (&source.subset, &mut font.code_to_gid)
                    {
                        for code in codes.iter_mut().filter(|code| **code != 0) {
                            *code = map.get(code).copied().unwrap_or(0);
                        }
                    }
                }
            }
        }
    }

    fn merged(&self, child: &PdfResources) -> PdfResources {
        let mut out = self.clone();
        for (k, v) in &child.fonts {
            out.fonts.insert(k.clone(), v.clone());
        }
        for (k, v) in &child.xobjects {
            out.xobjects.insert(k.clone(), *v);
        }
        for (k, v) in &child.extgstates {
            out.extgstates.insert(k.clone(), v.clone());
        }
        for (k, v) in &child.color_spaces {
            out.color_spaces.insert(k.clone(), v.clone());
        }
        for (k, v) in &child.shadings {
            out.shadings.insert(k.clone(), v.clone());
        }
        out.bind_generated_type3_fonts();
        out
    }
}

#[derive(Clone, Default)]
struct PdfExtGState {
    fill: Option<f32>,
    stroke: Option<f32>,
    soft_mask: Option<LoObject>,
}

#[derive(Clone)]
struct ParseState {
    ctm: Matrix,
    font_resource: Option<String>,
    font_name: String,
    font_size: Pt,
    text_matrix: Matrix,
    text_line_matrix: Matrix,
    text_leading: f32,
    char_spacing: f32,
    word_spacing: f32,
    text_h_scale: f32,
    text_rise: f32,
    text_render_mode: i64,
    active_fill_opacity: f32,
    active_stroke_opacity: f32,
    opacity_scale_fill: f32,
    opacity_scale_stroke: f32,
    fill_color_space: Option<RasterColorSpace>,
    stroke_color_space: Option<RasterColorSpace>,
    // A soft mask's coordinate system is fixed when `gs` installs it.
    soft_mask: Option<(LoObject, Matrix)>,
}

impl Default for ParseState {
    fn default() -> Self {
        Self {
            ctm: Matrix::identity(),
            font_resource: None,
            font_name: "Helvetica".to_string(),
            font_size: Pt::from_f32(12.0),
            text_matrix: Matrix::identity(),
            text_line_matrix: Matrix::identity(),
            text_leading: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            text_h_scale: 1.0,
            text_rise: 0.0,
            text_render_mode: 0,
            active_fill_opacity: 1.0,
            active_stroke_opacity: 1.0,
            opacity_scale_fill: 1.0,
            opacity_scale_stroke: 1.0,
            fill_color_space: Some(RasterColorSpace::Direct(RasterDirectColor::Gray)),
            stroke_color_space: Some(RasterColorSpace::Direct(RasterDirectColor::Gray)),
            soft_mask: None,
        }
    }
}

#[derive(Clone)]
struct ParsedPage {
    size: Size,
    commands: Vec<Command>,
}

#[derive(Default)]
struct PdfRasterCache {
    image_data_uri_by_object: HashMap<ObjectId, String>,
    page_width: f32,
    next_form: usize,
}

pub(crate) fn pdf_path_to_png_pages(
    path: &Path,
    dpi: u32,
    registry: Option<&FontRegistry>,
    shape_text: bool,
) -> Result<Vec<Vec<u8>>, FullBleedError> {
    let bytes = std::fs::read(path)?;
    pdf_bytes_to_png_pages(&bytes, dpi, registry, shape_text)
}

pub(crate) fn pdf_bytes_to_png_pages(
    bytes: &[u8],
    dpi: u32,
    registry: Option<&FontRegistry>,
    shape_text: bool,
) -> Result<Vec<Vec<u8>>, FullBleedError> {
    let doc = LoDocument::load_mem(bytes).map_err(pdf_err)?;
    let (pages, embedded_fonts) = parse_pdf_pages(&doc)?;
    if pages.is_empty() {
        return Err(FullBleedError::InvalidConfiguration(
            "pdf raster error: no pages".to_string(),
        ));
    }

    let mut embedded_registry = FontRegistry::new();
    for (font_name, font_bytes) in &embedded_fonts {
        let _ = embedded_registry.register_bytes((**font_bytes).clone(), Some(font_name));
    }
    let effective_registry = if embedded_fonts.is_empty() {
        registry
    } else {
        Some(&embedded_registry)
    };

    let mut out = Vec::with_capacity(pages.len());
    for parsed in pages {
        let document = Document {
            page_size: parsed.size,
            pages: vec![Page {
                commands: parsed.commands,
            }],
        };
        let mut pngs =
            raster::document_to_png_pages_from_pdf(&document, dpi, effective_registry, shape_text)?;
        if let Some(page_png) = pngs.pop() {
            out.push(page_png);
        } else {
            return Err(FullBleedError::InvalidConfiguration(
                "pdf raster error: no rendered page output".to_string(),
            ));
        }
    }
    Ok(out)
}

fn parse_pdf_pages(
    doc: &LoDocument,
) -> Result<(Vec<ParsedPage>, HashMap<String, Arc<Vec<u8>>>), FullBleedError> {
    let page_map = doc.get_pages();
    let mut out = Vec::with_capacity(page_map.len());
    let mut cache = PdfRasterCache::default();
    let mut embedded_fonts: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
    for (_page_no, page_id) in page_map {
        out.push(parse_page(doc, page_id, &mut cache, &mut embedded_fonts)?);
    }
    Ok((out, embedded_fonts))
}

fn parse_page(
    doc: &LoDocument,
    page_id: ObjectId,
    cache: &mut PdfRasterCache,
    embedded_fonts: &mut HashMap<String, Arc<Vec<u8>>>,
) -> Result<ParsedPage, FullBleedError> {
    let size = page_size_for_id(doc, page_id)?;
    cache.page_width = size.width.to_f32();
    let resources = resources_from_page(doc, page_id, embedded_fonts)?;
    let content_bytes = doc.get_page_content(page_id).map_err(pdf_err)?;
    let content = decode_content_with_fallback(&content_bytes)?;

    let mut state = ParseState::default();
    let mut stack: Vec<ParseState> = Vec::new();
    let mut commands: Vec<Command> = Vec::new();
    let mut visited_forms: HashSet<ObjectId> = HashSet::new();

    parse_operations(
        doc,
        &content.operations,
        &resources,
        size.height.to_f32(),
        &mut state,
        &mut stack,
        &mut commands,
        &mut visited_forms,
        cache,
        embedded_fonts,
    )?;

    Ok(ParsedPage { size, commands })
}

#[allow(clippy::too_many_arguments)]
fn parse_operations(
    doc: &LoDocument,
    operations: &[Operation],
    resources: &PdfResources,
    page_height: f32,
    state: &mut ParseState,
    stack: &mut Vec<ParseState>,
    commands: &mut Vec<Command>,
    visited_forms: &mut HashSet<ObjectId>,
    cache: &mut PdfRasterCache,
    embedded_fonts: &mut HashMap<String, Arc<Vec<u8>>>,
) -> Result<(), FullBleedError> {
    for op in operations {
        match op.operator.as_str() {
            "q" => {
                stack.push(state.clone());
                commands.push(Command::SaveState);
            }
            "Q" => {
                if let Some(prev) = stack.pop() {
                    *state = prev;
                }
                commands.push(Command::RestoreState);
            }
            "cm" => {
                if let Some([a, b, c, d, e, f]) = op_f32_6(op) {
                    state.ctm = state.ctm.concat(Matrix::from_operands(a, b, c, d, e, f));
                }
            }
            "w" => {
                if let Some(width) = op_f32(op, 0) {
                    commands.push(Command::SetLineWidth(Pt::from_f32(width.max(0.0))));
                }
            }
            "J" => {
                if let Some(cap) = op_i64(op, 0) {
                    commands.push(Command::SetLineCap(cap.clamp(0, 2) as u8));
                }
            }
            "j" => {
                if let Some(join) = op_i64(op, 0) {
                    commands.push(Command::SetLineJoin(join.clamp(0, 2) as u8));
                }
            }
            "M" => {
                if let Some(limit) = op_f32(op, 0) {
                    commands.push(Command::SetMiterLimit(Pt::from_f32(limit.max(0.0))));
                }
            }
            "d" => {
                if op.operands.len() >= 2 {
                    let pattern = op
                        .operands
                        .get(0)
                        .and_then(|o| o.as_array().ok())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(obj_to_f32)
                                .map(|v| Pt::from_f32(v.abs()))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let phase = op.operands.get(1).and_then(obj_to_f32).unwrap_or(0.0);
                    commands.push(Command::SetDash {
                        pattern,
                        phase: Pt::from_f32(phase),
                    });
                }
            }
            "gs" => {
                if let Some(name) = op_name(op, 0) {
                    if let Some(gs) = resources.extgstates.get(&name) {
                        if let Some(fill) = gs.fill {
                            state.active_fill_opacity = fill;
                        }
                        if let Some(stroke) = gs.stroke {
                            state.active_stroke_opacity = stroke;
                        }
                        if let Some(mask) = &gs.soft_mask {
                            state.soft_mask =
                                if resolve_object(doc, mask)?.as_name().ok() == Some(b"None") {
                                    None
                                } else {
                                    Some((mask.clone(), state.ctm))
                                };
                        }
                        let effective_fill =
                            (state.active_fill_opacity * state.opacity_scale_fill).clamp(0.0, 1.0);
                        let effective_stroke = (state.active_stroke_opacity
                            * state.opacity_scale_stroke)
                            .clamp(0.0, 1.0);
                        commands.push(Command::SetOpacity {
                            fill: effective_fill,
                            stroke: effective_stroke,
                        });
                    }
                }
            }
            "rg" => {
                if let Some([r, g, b]) = op_f32_3(op) {
                    state.fill_color_space = Some(RasterColorSpace::Direct(RasterDirectColor::Rgb));
                    commands.push(Command::SetFillColor(Color::rgb(r, g, b)));
                }
            }
            "RG" => {
                if let Some([r, g, b]) = op_f32_3(op) {
                    state.stroke_color_space =
                        Some(RasterColorSpace::Direct(RasterDirectColor::Rgb));
                    commands.push(Command::SetStrokeColor(Color::rgb(r, g, b)));
                }
            }
            "g" => {
                if let Some(gray) = op_f32(op, 0) {
                    state.fill_color_space =
                        Some(RasterColorSpace::Direct(RasterDirectColor::Gray));
                    commands.push(Command::SetFillColor(Color::rgb(gray, gray, gray)));
                }
            }
            "G" => {
                if let Some(gray) = op_f32(op, 0) {
                    state.stroke_color_space =
                        Some(RasterColorSpace::Direct(RasterDirectColor::Gray));
                    commands.push(Command::SetStrokeColor(Color::rgb(gray, gray, gray)));
                }
            }
            "k" => {
                if let Some([c, m, y, k]) = op_f32_4(op) {
                    state.fill_color_space =
                        Some(RasterColorSpace::Direct(RasterDirectColor::Cmyk));
                    let (r, g, b) = cmyk_to_rgb(c, m, y, k);
                    commands.push(Command::SetFillColor(Color::rgb(r, g, b)));
                }
            }
            "K" => {
                if let Some([c, m, y, k]) = op_f32_4(op) {
                    state.stroke_color_space =
                        Some(RasterColorSpace::Direct(RasterDirectColor::Cmyk));
                    let (r, g, b) = cmyk_to_rgb(c, m, y, k);
                    commands.push(Command::SetStrokeColor(Color::rgb(r, g, b)));
                }
            }
            "cs" => {
                if let Some(name) = op_name(op, 0) {
                    state.fill_color_space = resolve_named_color_space(resources, &name);
                }
            }
            "CS" => {
                if let Some(name) = op_name(op, 0) {
                    state.stroke_color_space = resolve_named_color_space(resources, &name);
                }
            }
            "sc" | "scn" => {
                let comps = op_numeric_operands(op);
                if let Some(color) =
                    color_from_components_in_space(&comps, state.fill_color_space.as_ref())
                {
                    commands.push(Command::SetFillColor(color));
                }
            }
            "SC" | "SCN" => {
                let comps = op_numeric_operands(op);
                if let Some(color) =
                    color_from_components_in_space(&comps, state.stroke_color_space.as_ref())
                {
                    commands.push(Command::SetStrokeColor(color));
                }
            }
            "m" => {
                if let Some([x, y]) = op_f32_2(op) {
                    let (x_pdf, y_pdf) = state.ctm.transform_point(x, y);
                    let (x_top, y_top) = to_top_left(x_pdf, y_pdf, page_height);
                    commands.push(Command::MoveTo {
                        x: Pt::from_f32(x_top),
                        y: Pt::from_f32(y_top),
                    });
                }
            }
            "l" => {
                if let Some([x, y]) = op_f32_2(op) {
                    let (x_pdf, y_pdf) = state.ctm.transform_point(x, y);
                    let (x_top, y_top) = to_top_left(x_pdf, y_pdf, page_height);
                    commands.push(Command::LineTo {
                        x: Pt::from_f32(x_top),
                        y: Pt::from_f32(y_top),
                    });
                }
            }
            "c" => {
                if let Some([x1, y1, x2, y2, x, y]) = op_f32_6(op) {
                    let (x1_pdf, y1_pdf) = state.ctm.transform_point(x1, y1);
                    let (x2_pdf, y2_pdf) = state.ctm.transform_point(x2, y2);
                    let (x_pdf, y_pdf) = state.ctm.transform_point(x, y);
                    let (x1_top, y1_top) = to_top_left(x1_pdf, y1_pdf, page_height);
                    let (x2_top, y2_top) = to_top_left(x2_pdf, y2_pdf, page_height);
                    let (x_top, y_top) = to_top_left(x_pdf, y_pdf, page_height);
                    commands.push(Command::CurveTo {
                        x1: Pt::from_f32(x1_top),
                        y1: Pt::from_f32(y1_top),
                        x2: Pt::from_f32(x2_top),
                        y2: Pt::from_f32(y2_top),
                        x: Pt::from_f32(x_top),
                        y: Pt::from_f32(y_top),
                    });
                }
            }
            "re" => {
                if let Some([x, y, w, h]) = op_f32_4(op) {
                    let p0 = state.ctm.transform_point(x, y);
                    let p1 = state.ctm.transform_point(x + w, y);
                    let p2 = state.ctm.transform_point(x + w, y + h);
                    let p3 = state.ctm.transform_point(x, y + h);
                    let (x0, y0) = to_top_left(p0.0, p0.1, page_height);
                    let (x1, y1) = to_top_left(p1.0, p1.1, page_height);
                    let (x2, y2) = to_top_left(p2.0, p2.1, page_height);
                    let (x3, y3) = to_top_left(p3.0, p3.1, page_height);
                    commands.push(Command::MoveTo {
                        x: Pt::from_f32(x0),
                        y: Pt::from_f32(y0),
                    });
                    commands.push(Command::LineTo {
                        x: Pt::from_f32(x1),
                        y: Pt::from_f32(y1),
                    });
                    commands.push(Command::LineTo {
                        x: Pt::from_f32(x2),
                        y: Pt::from_f32(y2),
                    });
                    commands.push(Command::LineTo {
                        x: Pt::from_f32(x3),
                        y: Pt::from_f32(y3),
                    });
                    commands.push(Command::ClosePath);
                }
            }
            "h" => commands.push(Command::ClosePath),
            "W" => commands.push(Command::ClipPath { evenodd: false }),
            "W*" => commands.push(Command::ClipPath { evenodd: true }),
            "f" | "F" => commands.push(Command::Fill),
            "f*" => commands.push(Command::FillEvenOdd),
            "S" => commands.push(Command::Stroke),
            "B" => commands.push(Command::FillStroke),
            "B*" => commands.push(Command::FillStrokeEvenOdd),
            "s" => {
                commands.push(Command::ClosePath);
                commands.push(Command::Stroke);
            }
            "b" => {
                commands.push(Command::ClosePath);
                commands.push(Command::FillStroke);
            }
            "b*" => {
                commands.push(Command::ClosePath);
                commands.push(Command::FillStrokeEvenOdd);
            }
            "n" => {
                // Path end without painting. Current raster command set has no explicit path reset.
            }
            "BT" => {
                state.text_matrix = Matrix::identity();
                state.text_line_matrix = Matrix::identity();
            }
            "ET" => {}
            "TL" => {
                if let Some(leading) = op_f32(op, 0) {
                    state.text_leading = leading;
                }
            }
            "Tc" => {
                if let Some(spacing) = op_f32(op, 0) {
                    state.char_spacing = spacing;
                }
            }
            "Tw" => {
                if let Some(spacing) = op_f32(op, 0) {
                    state.word_spacing = spacing;
                }
            }
            "Tz" => {
                if let Some(scale_percent) = op_f32(op, 0) {
                    state.text_h_scale = (scale_percent / 100.0).max(0.0);
                }
            }
            "Ts" => {
                if let Some(rise) = op_f32(op, 0) {
                    state.text_rise = rise;
                }
            }
            "Tr" => {
                if let Some(mode) = op_i64(op, 0) {
                    state.text_render_mode = mode.clamp(0, 7);
                }
            }
            "Tf" => {
                if let Some(font_res_name) = op_name(op, 0) {
                    let font_res =
                        resources
                            .fonts
                            .get(&font_res_name)
                            .cloned()
                            .unwrap_or_else(|| PdfFontResource {
                                font_name: font_res_name.clone(),
                                raster_font_name: None,
                                to_unicode: PdfToUnicodeMap::default(),
                                embedded_font: None,
                                metrics: PdfFontMetrics::default(),
                                code_to_gid: PdfCodeToGlyphMap::default(),
                                generated_type3: false,
                                synthetic_bold_millionths: 0,
                            });
                    let size = op_f32(op, 1).unwrap_or(12.0).abs();
                    state.font_resource = Some(font_res_name);
                    state.font_name = font_res
                        .raster_font_name
                        .as_ref()
                        .unwrap_or(&font_res.font_name)
                        .clone();
                    state.font_size = Pt::from_f32(size.max(0.0));
                    commands.push(Command::SetFontName(state.font_name.clone()));
                    commands.push(Command::SetFontSize(state.font_size));
                }
            }
            "Td" | "TD" => {
                if let Some([tx, ty]) = op_f32_2(op) {
                    if op.operator == "TD" {
                        state.text_leading = -ty;
                    }
                    let t = Matrix::translation(tx, ty);
                    state.text_line_matrix = state.text_line_matrix.concat(t);
                    state.text_matrix = state.text_line_matrix;
                }
            }
            "T*" => {
                let t = Matrix::translation(0.0, -state.text_leading);
                state.text_line_matrix = state.text_line_matrix.concat(t);
                state.text_matrix = state.text_line_matrix;
            }
            "Tm" => {
                if let Some([a, b, c, d, e, f]) = op_f32_6(op) {
                    let tm = Matrix::from_operands(a, b, c, d, e, f);
                    state.text_matrix = tm;
                    state.text_line_matrix = tm;
                }
            }
            "Tj" => {
                let current_font = state
                    .font_resource
                    .as_ref()
                    .and_then(|res| resources.fonts.get(res));
                let text_obj = op.operands.get(0);
                let codes = decode_operand_codes(text_obj, current_font);
                let emitted_glyph_run = codes
                    .as_deref()
                    .map(|run| emit_glyph_run(commands, state, page_height, run, current_font))
                    .unwrap_or(false);
                let decoded_text = decode_text_operand(text_obj, current_font).unwrap_or_default();
                let emitted_text_by_code = if emitted_glyph_run {
                    false
                } else {
                    match (codes.as_deref(), current_font) {
                        (Some(run), Some(font)) => {
                            emit_text_by_codes(commands, state, page_height, run, font)
                        }
                        _ => false,
                    }
                };
                if !emitted_glyph_run && !emitted_text_by_code && !decoded_text.is_empty() {
                    emit_text_auto(commands, state, page_height, &decoded_text);
                }
                let advance = text_obj
                    .and_then(|obj| {
                        estimate_text_advance_from_operand(obj, state, current_font, &decoded_text)
                    })
                    .unwrap_or_else(|| {
                        estimate_text_advance_fallback(&decoded_text, state, current_font)
                    });
                advance_text_matrix(state, advance);
            }
            "TJ" => {
                let current_font = state
                    .font_resource
                    .as_ref()
                    .and_then(|res| resources.fonts.get(res));
                if let Some(arr) = op.operands.get(0).and_then(|o| o.as_array().ok()) {
                    for item in arr {
                        let codes = decode_operand_codes(Some(item), current_font);
                        let emitted_glyph_run = codes
                            .as_deref()
                            .map(|run| {
                                emit_glyph_run(commands, state, page_height, run, current_font)
                            })
                            .unwrap_or(false);
                        let decoded_text =
                            decode_text_operand(Some(item), current_font).unwrap_or_default();
                        let emitted_text_by_code = if emitted_glyph_run {
                            false
                        } else {
                            match (codes.as_deref(), current_font) {
                                (Some(run), Some(font)) => {
                                    emit_text_by_codes(commands, state, page_height, run, font)
                                }
                                _ => false,
                            }
                        };
                        if !emitted_glyph_run && !emitted_text_by_code && !decoded_text.is_empty() {
                            emit_text_auto(commands, state, page_height, &decoded_text);
                        }
                        if emitted_glyph_run || emitted_text_by_code || !decoded_text.is_empty() {
                            let advance = estimate_text_advance_from_operand(
                                item,
                                state,
                                current_font,
                                &decoded_text,
                            )
                            .unwrap_or_else(|| {
                                estimate_text_advance_fallback(&decoded_text, state, current_font)
                            });
                            advance_text_matrix(state, advance);
                        } else if let Some(adj) = obj_to_f32(item) {
                            // TJ adjustment is thousandths of text-space units.
                            let tx = -(adj / 1000.0)
                                * state.font_size.to_f32()
                                * state.text_h_scale.max(0.0);
                            advance_text_matrix(state, tx);
                        }
                    }
                }
            }
            "sh" => {
                if let Some(name) = op_name(op, 0) {
                    let object = resources.shadings.get(&name).ok_or_else(|| {
                        FullBleedError::InvalidConfiguration(format!(
                            "pdf raster error: missing shading resource {name}"
                        ))
                    })?;
                    forms::paint_shading(
                        doc,
                        object,
                        resources,
                        state,
                        page_height,
                        commands,
                        visited_forms,
                        cache,
                        embedded_fonts,
                    )?;
                }
            }
            "Do" => {
                if let Some(name) = op_name(op, 0) {
                    if let Some(obj_id) = resources.xobjects.get(&name).copied() {
                        parse_xobject(
                            doc,
                            obj_id,
                            resources,
                            page_height,
                            state,
                            commands,
                            visited_forms,
                            cache,
                            embedded_fonts,
                        )?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn parse_xobject(
    doc: &LoDocument,
    obj_id: ObjectId,
    parent_resources: &PdfResources,
    page_height: f32,
    state: &ParseState,
    commands: &mut Vec<Command>,
    visited_forms: &mut HashSet<ObjectId>,
    cache: &mut PdfRasterCache,
    embedded_fonts: &mut HashMap<String, Arc<Vec<u8>>>,
) -> Result<(), FullBleedError> {
    let stream = doc
        .get_object(obj_id)
        .map_err(pdf_err)?
        .as_stream()
        .map_err(pdf_err)?;
    let subtype = stream
        .dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(name_bytes_to_string)
        .unwrap_or_default();

    if subtype == "Form" {
        if visited_forms.len() >= 64 || !visited_forms.insert(obj_id) {
            return Err(FullBleedError::InvalidConfiguration(
                "pdf raster error: cyclic or excessively deep form reference".to_string(),
            ));
        }
        let form_bytes = stream
            .get_plain_content()
            .map_err(|e| FullBleedError::InvalidConfiguration(format!("pdf raster error: {e}")))?;
        let form_content = decode_content_with_fallback(&form_bytes)?;
        let form_resources = match stream.dict.get(b"Resources") {
            Ok(obj) => resources_from_object(doc, obj, embedded_fonts)?,
            Err(_) => PdfResources::default(),
        };
        let merged_resources = parent_resources.merged(&form_resources);
        let form_matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .and_then(parse_matrix_object)
            .unwrap_or_else(Matrix::identity);
        let transparency_group = stream
            .dict
            .get(b"Group")
            .ok()
            .and_then(|obj| resolve_object(doc, obj).ok())
            .and_then(|obj| obj.as_dict().ok())
            .filter(|dict| {
                dict.get(b"S")
                    .ok()
                    .and_then(|obj| resolve_object(doc, obj).ok())
                    .and_then(|obj| obj.as_name().ok())
                    == Some(b"Transparency")
            });
        let is_transparency_group = transparency_group.is_some();
        let isolated_group = transparency_group
            .and_then(|dict| dict.get(b"I").ok())
            .and_then(|obj| resolve_object(doc, obj).ok())
            .is_some_and(|obj| matches!(obj, LoObject::Boolean(true)));

        let mut nested_state = state.clone();
        nested_state.ctm = nested_state.ctm.concat(form_matrix);
        let masked_group = is_transparency_group && state.soft_mask.is_some();
        if masked_group || isolated_group {
            // Composite the group's constant alpha (and any mask) once, after
            // its members paint. Both native offscreen form paths start with
            // unit alpha, matching PDF transparency-group initialization.
            nested_state.soft_mask = None;
            nested_state.active_fill_opacity = 1.0;
            nested_state.active_stroke_opacity = 1.0;
            nested_state.opacity_scale_fill = 1.0;
            nested_state.opacity_scale_stroke = 1.0;
        } else if is_transparency_group {
            nested_state.opacity_scale_fill =
                (state.opacity_scale_fill * state.active_fill_opacity).clamp(0.0, 1.0);
            nested_state.opacity_scale_stroke =
                (state.opacity_scale_stroke * state.active_stroke_opacity).clamp(0.0, 1.0);
        }
        let mut nested_stack = Vec::new();
        // Give forms their own path and graphics state, as PDF requires. Their
        // coordinates are already mapped into page space by the parser.
        let mut form_commands = Vec::new();
        // Keep a path-only form's affine transform on the raster graphics
        // state. Baking it into coordinates while leaving `w` in font units
        // makes small reusable glyph forms render as solid stroked boxes.
        // The native path renderer then transforms both outlines and strokes,
        // including nonuniform scale and shear, without a scalar approximation.
        if form_content.operations.iter().all(|op| {
            matches!(
                op.operator.as_str(),
                "m" | "l"
                    | "c"
                    | "h"
                    | "re"
                    | "f"
                    | "F"
                    | "f*"
                    | "S"
                    | "s"
                    | "B"
                    | "B*"
                    | "b"
                    | "b*"
                    | "w"
                    | "J"
                    | "j"
                    | "M"
            )
        }) {
            form_commands.push(nested_state.ctm.concat_command());
            nested_state.ctm = Matrix::identity();
        }
        forms::clip_bbox(
            doc,
            &stream.dict,
            nested_state.ctm,
            page_height,
            &mut form_commands,
        )?;
        parse_operations(
            doc,
            &form_content.operations,
            &merged_resources,
            page_height,
            &mut nested_state,
            &mut nested_stack,
            &mut form_commands,
            visited_forms,
            cache,
            embedded_fonts,
        )?;
        visited_forms.remove(&obj_id);
        if masked_group {
            forms::emit_with_soft_mask(
                doc,
                form_commands,
                parent_resources,
                state,
                page_height,
                commands,
                visited_forms,
                cache,
                embedded_fonts,
            )?;
        } else {
            forms::emit_form(form_commands, page_height, isolated_group, cache, commands);
        }
        return Ok(());
    }

    if subtype == "Image" {
        let data_uri = if let Some(cached) = cache.image_data_uri_by_object.get(&obj_id) {
            cached.clone()
        } else {
            let built = image_stream_to_data_uri(doc, stream).ok_or_else(|| {
                FullBleedError::InvalidConfiguration(
                    "pdf raster error: unsupported image xobject encoding".to_string(),
                )
            })?;
            cache.image_data_uri_by_object.insert(obj_id, built.clone());
            built
        };
        emit_image(commands, state.ctm, page_height, data_uri);
    }

    Ok(())
}

fn emit_image(commands: &mut Vec<Command>, ctm: Matrix, page_height: f32, resource_id: String) {
    // Compute in f64 so that small, nonzero scales and large f32 inputs do
    // not underflow or overflow when checking for a collapsed image.
    let det = f64::from(ctm.a) * f64::from(ctm.d) - f64::from(ctm.b) * f64::from(ctm.c);
    if det == 0.0 || !det.is_finite() || !ctm.e.is_finite() || !ctm.f.is_finite() {
        return;
    }
    let draw = |x, y, width, height| Command::DrawImage {
        x,
        y,
        width,
        height,
        resource_id,
        interpolate: false,
        source_clip: None,
    };
    if ctm.b == 0.0 && ctm.c == 0.0 && ctm.a > 0.0 && ctm.d > 0.0 {
        // Preserve existing edge rounding on the common upright path.
        let right = ctm.e + ctm.a;
        let top = ctm.f + ctm.d;
        if right > ctm.e && top > ctm.f {
            commands.push(draw(
                Pt::from_f32(ctm.e),
                Pt::from_f32(page_height - top),
                Pt::from_f32(right - ctm.e),
                Pt::from_f32(top - ctm.f),
            ));
        }
    } else {
        // An XObject occupies the PDF unit square. Transform the square
        // itself, keeping its orientation and the enclosing clip intact.
        let unit = Pt::from_f32(1.0);
        commands.push(Command::SaveState);
        commands.push(ctm.concat_command());
        commands.push(draw(Pt::ZERO, Pt::from_f32(page_height) - unit, unit, unit));
        commands.push(Command::RestoreState);
    }
}

fn emit_text(commands: &mut Vec<Command>, state: &ParseState, page_height: f32, text: &str) {
    if text.is_empty() {
        return;
    }
    if state.text_render_mode == 3 || state.text_render_mode == 7 {
        return;
    }
    let (tx, ty) = state.text_matrix.transform_point(0.0, state.text_rise);
    let (x_pdf, y_pdf) = state.ctm.transform_point(tx, ty);
    let effective_size = effective_font_size(state);
    let y_top = page_height - y_pdf - effective_size;
    commands.push(Command::SetFontSize(Pt::from_f32(effective_size)));
    commands.push(Command::DrawString {
        x: Pt::from_f32(x_pdf),
        y: Pt::from_f32(y_top),
        text: text.to_string(),
    });
}

fn emit_text_auto(commands: &mut Vec<Command>, state: &ParseState, page_height: f32, text: &str) {
    let combined = state.ctm.concat(state.text_matrix);
    if combined.b.abs() > 0.0001 || combined.c.abs() > 0.0001 {
        emit_text_transformed(commands, state, text);
    } else {
        emit_text(commands, state, page_height, text);
    }
}

fn emit_text_transformed(commands: &mut Vec<Command>, state: &ParseState, text: &str) {
    if text.is_empty() {
        return;
    }
    if state.text_render_mode == 3 || state.text_render_mode == 7 {
        return;
    }

    let combined = state.ctm.concat(state.text_matrix);
    let (x_pdf, y_pdf) = combined.transform_point(0.0, state.text_rise);
    commands.push(Command::DrawStringTransformed {
        x: Pt::from_f32(x_pdf),
        y: Pt::from_f32(y_pdf),
        text: text.to_string(),
        // Keep PDF linear terms as-is; raster base transform handles page y-axis conversion.
        m00: combined.a,
        m01: combined.b,
        m10: combined.c,
        m11: combined.d,
    });
}

fn emit_glyph_run(
    commands: &mut Vec<Command>,
    state: &ParseState,
    page_height: f32,
    codes: &[u16],
    font: Option<&PdfFontResource>,
) -> bool {
    if codes.is_empty() {
        return false;
    }
    if state.text_render_mode == 3 || state.text_render_mode == 7 {
        return false;
    }
    let Some(font) = font else {
        return false;
    };
    if font.embedded_font.is_none() {
        return false;
    }

    let mut glyph_ids = Vec::with_capacity(codes.len());
    let mut advances = Vec::with_capacity(codes.len());
    let combined = state.ctm.concat(state.text_matrix);
    let bold = font.synthetic_bold_millionths > 0;
    let transformed_bold = bold
        && ((combined.a - 1.0).abs() >= 0.000001
            || combined.b.abs() >= 0.000001
            || combined.c.abs() >= 0.000001
            || (combined.d - 1.0).abs() >= 0.000001);
    for code in codes {
        let Some(gid) = glyph_id_for_code(font, *code) else {
            return false;
        };
        glyph_ids.push(gid);
        let tx = glyph_advance_text_space(*code, state, font);
        if transformed_bold {
            advances.push((Pt::from_f32(tx), Pt::ZERO));
        } else {
            let ux = combined.a * tx;
            let uy = combined.b * tx;
            advances.push((Pt::from_f32(ux), Pt::from_f32(uy)));
        }
    }

    let (x_pdf, y_pdf) = combined.transform_point(0.0, state.text_rise);
    let y_top = page_height - y_pdf;
    if bold {
        // Apply the full transform to both the pen and stroked outlines.
        // DrawSyntheticBoldGlyphRun takes its origin in top-down coordinates.
        if transformed_bold {
            commands.push(Command::SaveState);
            commands.push(Command::ConcatMatrix {
                a: combined.a,
                b: -combined.b,
                c: -combined.c,
                d: combined.d,
                e: Pt::from_f32(x_pdf),
                f: Pt::from_f32(-y_pdf),
            });
        }
        let stroke_width = Pt::from_f32(
            state.font_size.to_f32() * font.synthetic_bold_millionths as f32 / 1_000_000.0,
        );
        commands.push(Command::DrawSyntheticBoldGlyphRun {
            x: if transformed_bold {
                Pt::ZERO
            } else {
                Pt::from_f32(x_pdf)
            },
            y: Pt::from_f32(if transformed_bold { page_height } else { y_top }),
            offsets: vec![(Pt::ZERO, Pt::ZERO); glyph_ids.len()],
            glyph_ids,
            advances,
            stroke_width,
        });
        if transformed_bold {
            commands.push(Command::RestoreState);
        }
    } else {
        commands.push(Command::DrawGlyphRun {
            x: Pt::from_f32(x_pdf),
            y: Pt::from_f32(y_top),
            glyph_ids,
            advances,
            // Keep PDF linear terms as-is; raster base transform handles page y-axis conversion.
            m00: combined.a,
            m01: combined.b,
            m10: combined.c,
            m11: combined.d,
        });
    }
    true
}

fn emit_text_by_codes(
    commands: &mut Vec<Command>,
    state: &ParseState,
    page_height: f32,
    codes: &[u16],
    font: &PdfFontResource,
) -> bool {
    if codes.is_empty() {
        return false;
    }

    let mut emitted = false;
    let mut cursor = state.clone();
    for code in codes {
        let decoded = decode_single_code(*code, font);
        if !decoded.is_empty() {
            emit_text_auto(commands, &cursor, page_height, &decoded);
            emitted = true;
        }
        let adv = glyph_advance_text_space(*code, &cursor, font);
        advance_text_matrix(&mut cursor, adv);
    }
    emitted
}

fn decode_single_code(code: u16, font: &PdfFontResource) -> String {
    // ToUnicode describes searchable text. Standard fonts paint the glyph chosen
    // by their encoding, even when a ToUnicode map assigns it different text.
    if font.metrics.standard14 {
        return u8::try_from(code)
            .ok()
            .and_then(|code| font.metrics.single_byte_code_map.get(&code))
            .cloned()
            .unwrap_or_default();
    }
    if let Some(mapped) = font.to_unicode.get_u16(code, font.metrics.code_encoding) {
        return mapped;
    }

    if font.metrics.code_encoding == PdfCharCodeWidthEncoding::SingleByte {
        let b = (code & 0x00FF) as u8;
        if let Some(mapped) = font.metrics.single_byte_code_map.get(&b) {
            return mapped.clone();
        }
        return font
            .metrics
            .single_byte_text_encoding
            .decode_byte(b)
            .map(|ch| ch.to_string())
            .unwrap_or_default();
    }

    char::from_u32(code as u32)
        .map(|ch| ch.to_string())
        .unwrap_or_default()
}

fn glyph_id_for_code(font: &PdfFontResource, code: u16) -> Option<u16> {
    match &font.code_to_gid {
        PdfCodeToGlyphMap::None => None,
        PdfCodeToGlyphMap::Identity => Some(code),
        PdfCodeToGlyphMap::Table(table) => table.get(code as usize).copied().or(Some(code)),
        PdfCodeToGlyphMap::Mapped(map) => Some(map.get(&code).copied().unwrap_or(0)),
    }
}

fn glyph_advance_text_space(code: u16, state: &ParseState, font: &PdfFontResource) -> f32 {
    let width = font
        .metrics
        .widths
        .get(&code)
        .copied()
        .unwrap_or(font.metrics.default_width)
        .max(0.0);
    let mut advance = (width / 1000.0) * state.font_size.to_f32() + state.char_spacing;
    if code_is_space(font, code) {
        advance += state.word_spacing;
    }
    advance * state.text_h_scale.max(0.0)
}

fn advance_text_matrix(state: &mut ParseState, tx: f32) {
    state.text_matrix = state.text_matrix.concat(Matrix::translation(tx, 0.0));
}

fn estimate_text_advance_from_operand(
    obj: &LoObject,
    state: &ParseState,
    font: Option<&PdfFontResource>,
    text: &str,
) -> Option<f32> {
    let bytes = obj.as_str().ok()?;
    let font = font?;
    advance_from_pdf_codes(bytes, state, font)
        .or_else(|| Some(estimate_text_advance_fallback(text, state, Some(font))))
}

fn advance_from_pdf_codes(bytes: &[u8], state: &ParseState, font: &PdfFontResource) -> Option<f32> {
    let codes = pdf_string_codes(bytes, font.metrics.code_encoding)?;
    if codes.is_empty() {
        return Some(0.0);
    }

    let mut sum = 0.0f32;
    let font_size = state.font_size.to_f32();
    for code in codes {
        let width = font
            .metrics
            .widths
            .get(&code)
            .copied()
            .unwrap_or(font.metrics.default_width)
            .max(0.0);
        sum += (width / 1000.0) * font_size + state.char_spacing;
        if code_is_space(font, code) {
            sum += state.word_spacing;
        }
    }

    Some(sum * state.text_h_scale.max(0.0))
}

fn pdf_string_codes(bytes: &[u8], encoding: PdfCharCodeWidthEncoding) -> Option<Vec<u16>> {
    match encoding {
        PdfCharCodeWidthEncoding::SingleByte => {
            let mut out = Vec::with_capacity(bytes.len());
            for b in bytes {
                out.push(*b as u16);
            }
            Some(out)
        }
        PdfCharCodeWidthEncoding::TwoByteBigEndian => {
            if bytes.len() < 2 {
                return None;
            }
            let mut out = Vec::with_capacity(bytes.len() / 2);
            for chunk in bytes.chunks_exact(2) {
                out.push(u16::from_be_bytes([chunk[0], chunk[1]]));
            }
            Some(out)
        }
    }
}

fn code_is_space(font: &PdfFontResource, code: u16) -> bool {
    if code == 0x0020 {
        return true;
    }
    if code <= u8::MAX as u16 {
        if let Some(mapped) = font.metrics.single_byte_code_map.get(&(code as u8)) {
            if mapped.chars().all(|ch| ch == ' ' || ch == '\u{00A0}') {
                return true;
            }
        }
    }
    font.to_unicode
        .get_u16(code, font.metrics.code_encoding)
        .map(|mapped| mapped == " ")
        .unwrap_or(false)
}

fn estimate_text_advance_fallback(
    text: &str,
    state: &ParseState,
    font: Option<&PdfFontResource>,
) -> f32 {
    let glyph_advance = estimate_glyph_advance_fallback(text, state, font);
    let fallback = state.font_size.to_f32().max(0.01) * 0.5;
    let mut sum = 0.0f32;
    for (idx, ch) in text.chars().enumerate() {
        sum += glyph_advance.get(idx).copied().unwrap_or(fallback) + state.char_spacing;
        if ch == ' ' {
            sum += state.word_spacing;
        }
    }
    sum * state.text_h_scale.max(0.0)
}

fn estimate_glyph_advance_fallback(
    text: &str,
    state: &ParseState,
    font: Option<&PdfFontResource>,
) -> Vec<f32> {
    let fallback = state.font_size.to_f32().max(0.01) * 0.5;
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let Some(font_bytes) = font
        .and_then(|f| f.embedded_font.as_ref())
        .map(|arc| arc.as_slice())
    else {
        return vec![fallback; chars.len()];
    };
    let Ok(face) = Face::parse(font_bytes, 0) else {
        return vec![fallback; chars.len()];
    };
    let upem = face.units_per_em().max(1) as f32;
    let scale = state.font_size.to_f32() / upem;
    let mut out = Vec::with_capacity(chars.len());
    for ch in chars {
        let adv = face
            .glyph_index(ch as u32)
            .and_then(|gid| face.glyph_hor_advance(gid))
            .map(|w| (w as f32) * scale)
            .unwrap_or(fallback);
        out.push(adv);
    }
    out
}

fn text_matrix_scale_x(m: Matrix) -> f32 {
    (m.a * m.a + m.b * m.b).sqrt()
}

fn text_matrix_scale_y(m: Matrix) -> f32 {
    (m.c * m.c + m.d * m.d).sqrt()
}

fn effective_font_size(state: &ParseState) -> f32 {
    let sx = text_matrix_scale_x(state.text_matrix);
    let sy = text_matrix_scale_y(state.text_matrix);
    let matrix_scale = if sy > 0.0001 {
        sy
    } else if sx > 0.0001 {
        sx
    } else {
        1.0
    };
    (state.font_size.to_f32() * matrix_scale).max(0.01)
}

pub(crate) fn extract_text_chunks(
    document: &LoDocument,
    page_numbers: &[u32],
) -> Vec<PdfResult<String>> {
    let pages = document.get_pages();
    let mut output = Vec::new();
    for page_number in page_numbers {
        let Some(page_id) = pages.get(page_number).copied() else {
            output.push(Err(PdfError::Parse(format!(
                "page {page_number} not found"
            ))));
            continue;
        };
        match extract_page_text_chunks(document, page_id) {
            Ok(chunks) => output.extend(chunks.into_iter().map(Ok)),
            Err(error) => output.push(Err(error)),
        }
    }
    output
}

fn extract_page_text_chunks(document: &LoDocument, page_id: ObjectId) -> PdfResult<Vec<String>> {
    let mut text = PageText {
        document,
        chunks: Vec::new(),
        shared: HashMap::new(),
        active: Vec::new(),
        paint_only: HashSet::new(),
        form_bytes_left: 64 * 1024 * 1024,
    };
    let resources = match document.get_page_attribute(page_id, b"Resources") {
        Ok(obj) => text.resources(obj)?,
        Err(_) => Arc::default(),
    };
    let bytes = document.get_page_content(page_id)?;
    let content = decode_content_with_fallback(&bytes).map_err(text_extraction_error)?;
    text.read(&content, &resources, None)?;
    Ok(text.chunks)
}

/// Walk only forms placed by Do, in paint order. An opacity group can own
/// all the text on a page. A resource dictionary can also list unused forms
/// or the form currently being read, so walking the dictionary is incorrect.
struct PageText<'a> {
    document: &'a LoDocument,
    chunks: Vec<String>,
    shared: HashMap<ObjectId, Arc<PdfResources>>,
    active: Vec<ObjectId>,
    paint_only: HashSet<ObjectId>,
    form_bytes_left: usize,
}

impl PageText<'_> {
    fn resources(&mut self, obj: &LoObject) -> PdfResult<Arc<PdfResources>> {
        // Fullbleed pages and their isolated forms share a resources object.
        // Decode its font maps once, including the Type 3 ToUnicode entries.
        let id = obj.as_reference().ok();
        if let Some(found) = id.and_then(|k| self.shared.get(&k)) {
            return Ok(found.clone());
        }
        let resources = Arc::new(
            resources_from_object(self.document, obj, &mut HashMap::new())
                .map_err(text_extraction_error)?,
        );
        if let Some(id) = id {
            self.shared.insert(id, resources.clone());
        }
        Ok(resources)
    }

    fn read<'a>(
        &mut self,
        content: &Content,
        resources: &'a PdfResources,
        mut font: Option<&'a PdfFontResource>,
    ) -> PdfResult<()> {
        let mut stack = Vec::new();
        let mut text = String::new();
        for op in &content.operations {
            let name = || {
                op.operands
                    .first()
                    .and_then(|object| object.as_name().ok())
                    .map(name_bytes_to_string)
            };
            match op.operator.as_str() {
                "q" => stack.push(font),
                "Q" => {
                    if let Some(previous) = stack.pop() {
                        font = previous;
                    }
                }
                "Tf" => {
                    flush_text_chunk(&mut self.chunks, &mut text);
                    font = name().and_then(|key| resources.fonts.get(&key));
                }
                "Do" => {
                    if let Some(&id) = name().and_then(|key| resources.xobjects.get(&key)) {
                        self.form(id, resources, font, &mut text)?;
                    }
                }
                "Tj" | "TJ" => {
                    if let Some(object) = op.operands.first() {
                        collect_extracted_text(&mut text, object, font);
                        if op.operator == "TJ" && !text.ends_with(' ') {
                            text.push(' ');
                        }
                    }
                }
                "'" | "\"" => {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    if let Some(object) = op.operands.last() {
                        collect_extracted_text(&mut text, object, font);
                    }
                }
                "ET" => {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                }
                _ => {}
            }
        }
        flush_text_chunk(&mut self.chunks, &mut text);
        Ok(())
    }

    fn form(
        &mut self,
        id: ObjectId,
        parent: &PdfResources,
        font: Option<&PdfFontResource>,
        preceding: &mut String,
    ) -> PdfResult<()> {
        if self.paint_only.contains(&id) {
            return Ok(());
        }
        let stream = self.document.get_object(id)?.as_stream()?;
        if stream.dict.get(b"Subtype").and_then(LoObject::as_name).ok() != Some(b"Form") {
            return Ok(());
        }
        if self.active.len() >= 64 || self.active.contains(&id) {
            return Err(PdfError::Parse(
                "cyclic or excessively deep form reference in page text".into(),
            ));
        }
        let bytes = stream.get_plain_content()?;
        // Depth alone cannot bound a tree of repeated placements. Charge
        // each expansion to the page, including repeated uses of one object.
        self.form_bytes_left = self
            .form_bytes_left
            .checked_sub(bytes.len())
            .ok_or_else(|| PdfError::Parse("page text form expansion limit exceeded".into()))?;
        let content = decode_content_with_fallback(&bytes).map_err(text_extraction_error)?;
        if !content
            .operations
            .iter()
            .any(|op| matches!(op.operator.as_str(), "Do" | "Tj" | "TJ" | "'" | "\""))
        {
            // Reusable glyph outlines have no text operators. Their paired
            // text is in the parent stream and must be extracted only once.
            self.paint_only.insert(id);
            return Ok(());
        }
        let local = stream
            .dict
            .get(b"Resources")
            .ok()
            .map(|obj| self.resources(obj))
            .transpose()?;
        flush_text_chunk(&mut self.chunks, preceding);
        self.active.push(id);
        self.read(&content, local.as_deref().unwrap_or(parent), font)?;
        self.active.pop();
        Ok(())
    }
}

fn collect_extracted_text(output: &mut String, object: &LoObject, font: Option<&PdfFontResource>) {
    match object {
        LoObject::String(_, _) => {
            if let Some(text) = decode_text_operand(Some(object), font) {
                output.push_str(&text);
            }
        }
        LoObject::Array(items) => {
            for item in items {
                collect_extracted_text(output, item, font);
            }
        }
        LoObject::Integer(adjustment) if *adjustment < -100 => output.push(' '),
        LoObject::Real(adjustment) if *adjustment < -100.0 => output.push(' '),
        _ => {}
    }
}

fn flush_text_chunk(output: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        output.push(std::mem::take(current));
    }
}

fn text_extraction_error(error: FullBleedError) -> PdfError {
    PdfError::Parse(format!("text extraction failed: {error}"))
}

fn decode_text_operand(obj: Option<&LoObject>, font: Option<&PdfFontResource>) -> Option<String> {
    let obj = obj?;
    if let Some(bytes) = obj.as_str().ok() {
        if let Some(font_resource) = font {
            if !font_resource.to_unicode.is_empty() {
                if let Some(decoded) = decode_with_to_unicode(bytes, &font_resource.to_unicode) {
                    return Some(decoded);
                }
            }
            if font_resource.metrics.code_encoding == PdfCharCodeWidthEncoding::SingleByte {
                return Some(decode_single_byte_text(bytes, &font_resource.metrics));
            }
        }
    }
    if let Ok(decoded) = crate::pdf_native::decode_text_string(obj) {
        return Some(decoded);
    }
    if let Ok(bytes) = obj.as_str() {
        return Some(String::from_utf8_lossy(bytes).to_string());
    }
    None
}

fn decode_operand_codes(
    obj: Option<&LoObject>,
    font: Option<&PdfFontResource>,
) -> Option<Vec<u16>> {
    let obj = obj?;
    let bytes = obj.as_str().ok()?;
    let encoding = font
        .map(|f| f.metrics.code_encoding)
        .unwrap_or(PdfCharCodeWidthEncoding::SingleByte);
    pdf_string_codes(bytes, encoding)
}

fn decode_with_to_unicode(bytes: &[u8], cmap: &PdfToUnicodeMap) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    let mut out = String::new();
    let mut mapped_any = false;
    let mut code = 0u32;
    let mut code_len = 0u8;
    for byte in bytes {
        code = (code << 8) | u32::from(*byte);
        code_len += 1;
        if let Some(mapped) = cmap.get(code_len, code) {
            out.push_str(&mapped);
            mapped_any = true;
            code = 0;
            code_len = 0;
        } else if code_len == 4 {
            out.push('\u{fffd}');
            code = 0;
            code_len = 0;
        }
    }
    if code_len > 0 {
        if let Some(mapped) = cmap.get(code_len, code) {
            out.push_str(&mapped);
            mapped_any = true;
        } else {
            out.push('\u{fffd}');
        }
    }
    if mapped_any {
        return Some(out);
    }
    None
}

fn decode_single_byte_text(bytes: &[u8], metrics: &PdfFontMetrics) -> String {
    let mut out = String::with_capacity(bytes.len());
    for b in bytes {
        if let Some(mapped) = metrics.single_byte_code_map.get(b) {
            out.push_str(mapped);
            continue;
        }
        if let Some(decoded) = metrics.single_byte_text_encoding.decode_byte(*b) {
            out.push(decoded);
        }
    }
    out
}
fn resources_from_page(
    doc: &LoDocument,
    page_id: ObjectId,
    embedded_fonts: &mut HashMap<String, Arc<Vec<u8>>>,
) -> Result<PdfResources, FullBleedError> {
    match doc.get_page_attribute(page_id, b"Resources") {
        Ok(obj) => resources_from_object(doc, obj, embedded_fonts),
        Err(_) => Ok(PdfResources::default()),
    }
}

fn resources_from_object(
    doc: &LoDocument,
    obj: &LoObject,
    embedded_fonts: &mut HashMap<String, Arc<Vec<u8>>>,
) -> Result<PdfResources, FullBleedError> {
    let resolved = resolve_object(doc, obj)?;
    let dict = match resolved {
        LoObject::Dictionary(d) => d,
        _ => return Ok(PdfResources::default()),
    };

    let mut out = PdfResources::default();

    if let Ok(font_obj) = dict.get(b"Font") {
        let font_dict = resolve_dict(doc, font_obj)?;
        for (name, font_ref_obj) in font_dict.iter() {
            let resource_name = name_bytes_to_string(name);
            let mut font = resolve_font_resource(doc, font_ref_obj)?;
            if let Some(data) = font.embedded_font.as_ref() {
                // Different PDFs can embed different subsets under the same
                // BaseFont name. Glyph IDs belong to the font program, not its
                // family name or a document-local resource label such as F1.
                let identity = fullbleed_audit_contract::sha256::Sha256::digest(data);
                let raster_name = format!(
                    "FullbleedPdfFont{}",
                    identity
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                embedded_fonts
                    .entry(raster_name.clone())
                    .or_insert_with(|| data.clone());
                font.raster_font_name = Some(raster_name);
            }
            out.fonts.insert(resource_name, font);
        }
        // Fullbleed's reusable synthetic-bold Type 3 fonts contain glyph
        // programs rather than a second embedded font stream. Associate them
        // with a source face in this resource scope, never a same-named font
        // from a different page or form. Inherited resources are handled by merged().
        out.bind_generated_type3_fonts();
    }

    if let Ok(xobj_obj) = dict.get(b"XObject") {
        let xobj_dict = resolve_dict(doc, xobj_obj)?;
        for (name, ref_obj) in xobj_dict.iter() {
            if let Ok(id) = ref_obj.as_reference() {
                out.xobjects.insert(name_bytes_to_string(name), id);
            }
        }
    }

    if let Ok(color_space_obj) = dict.get(b"ColorSpace") {
        let color_space_dict = resolve_dict(doc, color_space_obj)?;
        for (name, cs_obj) in color_space_dict.iter() {
            if let Some(cs) = parse_raster_color_space(doc, cs_obj) {
                out.color_spaces.insert(name_bytes_to_string(name), cs);
            }
        }
    }

    if let Ok(shading_obj) = dict.get(b"Shading") {
        for (name, object) in resolve_dict(doc, shading_obj)?.iter() {
            out.shadings
                .insert(name_bytes_to_string(name), object.clone());
        }
    }

    if let Ok(gs_obj) = dict.get(b"ExtGState") {
        let gs_dict = resolve_dict(doc, gs_obj)?;
        for (name, gs_ref_obj) in gs_dict.iter() {
            let gs_name = name_bytes_to_string(name);
            let resolved_gs = resolve_object(doc, gs_ref_obj)?;
            let gs_dict = match resolved_gs {
                LoObject::Dictionary(d) => d,
                _ => continue,
            };
            let fill = gs_dict
                .get(b"ca")
                .ok()
                .and_then(|value| resolved_obj_to_f32(doc, value))
                .map(|value| value.clamp(0.0, 1.0));
            let stroke = gs_dict
                .get(b"CA")
                .ok()
                .and_then(|value| resolved_obj_to_f32(doc, value))
                .map(|value| value.clamp(0.0, 1.0));
            out.extgstates.insert(
                gs_name,
                PdfExtGState {
                    fill,
                    stroke,
                    soft_mask: gs_dict.get(b"SMask").ok().cloned(),
                },
            );
        }
    }

    Ok(out)
}

fn resolve_font_resource(
    doc: &LoDocument,
    obj: &LoObject,
) -> Result<PdfFontResource, FullBleedError> {
    let resolved = resolve_object(doc, obj)?;
    let dict = match resolved {
        LoObject::Dictionary(d) => d,
        _ => {
            return Ok(PdfFontResource {
                font_name: "Helvetica".to_string(),
                raster_font_name: None,
                to_unicode: PdfToUnicodeMap::default(),
                embedded_font: None,
                metrics: PdfFontMetrics::default(),
                code_to_gid: PdfCodeToGlyphMap::default(),
                generated_type3: false,
                synthetic_bold_millionths: 0,
            });
        }
    };
    let raw_font_name = dict
        .get(b"BaseFont")
        .ok()
        .and_then(|obj| obj.as_name().ok())
        .map(name_bytes_to_string)
        .map(|name| normalize_pdf_font_name(&name))
        .unwrap_or_else(|| "Helvetica".to_string());
    let generated_type3 = parse_fullbleed_type3_font_name(&raw_font_name);
    let font_name = generated_type3
        .as_ref()
        .map(|(logical_name, _)| logical_name.clone())
        .unwrap_or(raw_font_name);
    let to_unicode = parse_to_unicode_cmap(doc, dict);
    let embedded_font = resolve_embedded_font_bytes(doc, dict).map(Arc::new);
    let metrics = parse_font_metrics(doc, dict, &to_unicode);
    let code_to_gid = parse_code_to_gid_map(doc, dict, metrics.code_encoding);
    Ok(PdfFontResource {
        font_name,
        raster_font_name: None,
        to_unicode,
        embedded_font,
        metrics,
        code_to_gid,
        generated_type3: generated_type3.is_some(),
        synthetic_bold_millionths: generated_type3.map_or(0, |(_, strength)| strength),
    })
}

fn parse_font_metrics(
    doc: &LoDocument,
    font_dict: &LoDictionary,
    to_unicode: &PdfToUnicodeMap,
) -> PdfFontMetrics {
    let subtype = font_dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(name_bytes_to_string)
        .unwrap_or_default();

    if subtype == "Type0" {
        return parse_type0_font_metrics(doc, font_dict, to_unicode);
    }
    parse_simple_font_metrics(doc, font_dict)
}

fn parse_type0_font_metrics(
    doc: &LoDocument,
    font_dict: &LoDictionary,
    to_unicode: &PdfToUnicodeMap,
) -> PdfFontMetrics {
    let encoding_name = font_dict
        .get(b"Encoding")
        .ok()
        .and_then(|o| resolve_object(doc, o).ok())
        .and_then(|o| o.as_name().ok())
        .map(name_bytes_to_string)
        .unwrap_or_default();
    let code_encoding = if encoding_name == "Identity-H" || encoding_name == "Identity-V" {
        PdfCharCodeWidthEncoding::TwoByteBigEndian
    } else if to_unicode.has_multibyte_codes() {
        PdfCharCodeWidthEncoding::TwoByteBigEndian
    } else {
        PdfCharCodeWidthEncoding::SingleByte
    };

    let mut default_width = 1000.0f32;
    let mut widths = HashMap::new();

    if let Some(descendant_dict) = font_dict
        .get(b"DescendantFonts")
        .ok()
        .and_then(|o| resolve_object(doc, o).ok())
        .and_then(|o| o.as_array().ok())
        .and_then(|arr| arr.first())
        .and_then(|obj| resolve_object(doc, obj).ok())
        .and_then(|obj| obj.as_dict().ok())
    {
        if let Ok(dw_obj) = descendant_dict.get(b"DW") {
            if let Some(dw) = resolved_obj_to_f32(doc, dw_obj) {
                default_width = dw.max(0.0);
            }
        }
        if let Ok(w_obj) = descendant_dict.get(b"W") {
            widths = parse_cid_font_widths(doc, w_obj);
        }
        if descendant_dict
            .get(b"Subtype")
            .and_then(LoObject::as_name)
            .ok()
            == Some(b"CIDFontType0".as_slice())
        {
            if let Some(code_to_cid) = parse_cid_encoding_map(doc, font_dict) {
                widths = code_to_cid
                    .into_iter()
                    .map(|(code, cid)| (code, widths.get(&cid).copied().unwrap_or(default_width)))
                    .collect();
            }
        }
    }

    PdfFontMetrics {
        default_width,
        widths,
        code_encoding,
        single_byte_text_encoding: PdfSingleByteTextEncoding::default(),
        single_byte_code_map: HashMap::new(),
        standard14: false,
    }
}

fn parse_code_to_gid_map(
    doc: &LoDocument,
    font_dict: &LoDictionary,
    code_encoding: PdfCharCodeWidthEncoding,
) -> PdfCodeToGlyphMap {
    let subtype = font_dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(name_bytes_to_string)
        .unwrap_or_default();
    if subtype == "Type3" {
        return parse_type3_code_to_gid_map(doc, font_dict);
    }
    if subtype != "Type0" {
        return PdfCodeToGlyphMap::None;
    }

    let descendant_dict = font_dict
        .get(b"DescendantFonts")
        .ok()
        .and_then(|o| resolve_object(doc, o).ok())
        .and_then(|o| o.as_array().ok())
        .and_then(|arr| arr.first())
        .and_then(|obj| resolve_object(doc, obj).ok())
        .and_then(|obj| obj.as_dict().ok());
    let Some(descendant_dict) = descendant_dict else {
        return PdfCodeToGlyphMap::None;
    };

    if descendant_dict
        .get(b"Subtype")
        .and_then(LoObject::as_name)
        .ok()
        == Some(b"CIDFontType0".as_slice())
    {
        let mapping = (|| {
            let data = resolve_embedded_font_bytes(doc, font_dict)?;
            let face = Face::parse(&data, 0).ok()?;
            let cid_to_glyph: HashMap<_, _> = crate::sfnt_cff::cid_to_glyph_map(&face)?
                .into_iter()
                .collect();
            let encoding = resolve_object(doc, font_dict.get(b"Encoding").ok()?).ok()?;
            if matches!(encoding.as_name().ok(), Some(b"Identity-H" | b"Identity-V")) {
                return Some(cid_to_glyph);
            }
            Some(
                parse_cid_encoding_map(doc, font_dict)?
                    .into_iter()
                    .map(|(code, cid)| (code, cid_to_glyph.get(&cid).copied().unwrap_or(0)))
                    .collect(),
            )
        })();
        return mapping.map(PdfCodeToGlyphMap::Mapped).unwrap_or_default();
    }

    if let Ok(cid_to_gid_obj) = descendant_dict.get(b"CIDToGIDMap") {
        if let Ok(resolved) = resolve_object(doc, cid_to_gid_obj) {
            if let Ok(name) = resolved.as_name() {
                if name == b"Identity" {
                    return PdfCodeToGlyphMap::Identity;
                }
            } else if let Ok(stream) = resolved.as_stream() {
                if let Ok(bytes) = stream.get_plain_content() {
                    let mut table = Vec::with_capacity(bytes.len() / 2);
                    for chunk in bytes.chunks_exact(2) {
                        table.push(u16::from_be_bytes([chunk[0], chunk[1]]));
                    }
                    if !table.is_empty() {
                        return PdfCodeToGlyphMap::Table(table);
                    }
                }
            }
        }
    }

    let _ = code_encoding;
    PdfCodeToGlyphMap::None
}

fn parse_cid_encoding_map(doc: &LoDocument, font_dict: &LoDictionary) -> Option<HashMap<u16, u16>> {
    let stream = resolve_object(doc, font_dict.get(b"Encoding").ok()?)
        .ok()?
        .as_stream()
        .ok()?;
    let bytes = stream.get_plain_content().ok()?;
    let tokens = tokenize_to_unicode_cmap(&bytes);
    let source = |token: &CMapToken| match token {
        CMapToken::Hex(bytes) if bytes.len() <= 2 => {
            cmap_source_code(bytes).and_then(|(_, code)| u16::try_from(code).ok())
        }
        _ => None,
    };
    let cid = |token: &CMapToken| match token {
        CMapToken::Word(bytes) => std::str::from_utf8(bytes).ok()?.parse::<u16>().ok(),
        _ => None,
    };
    let mut map = HashMap::new();
    let mut index = 0;
    while index < tokens.len() {
        if token_is_word(&tokens[index], b"begincidchar") {
            index += 1;
            while index + 1 < tokens.len() && !token_is_word(&tokens[index], b"endcidchar") {
                if let (Some(code), Some(value)) = (source(&tokens[index]), cid(&tokens[index + 1]))
                {
                    map.insert(code, value);
                    index += 2;
                } else {
                    index += 1;
                }
            }
        } else if token_is_word(&tokens[index], b"begincidrange") {
            index += 1;
            while index + 2 < tokens.len() && !token_is_word(&tokens[index], b"endcidrange") {
                if let (Some(start), Some(end), Some(first)) = (
                    source(&tokens[index]),
                    source(&tokens[index + 1]),
                    cid(&tokens[index + 2]),
                ) {
                    if let Some(length) = end.checked_sub(start) {
                        if first.checked_add(length).is_some() {
                            for offset in 0..=length {
                                map.insert(start + offset, first + offset);
                            }
                        }
                    }
                    index += 3;
                } else {
                    index += 1;
                }
            }
        }
        index += 1;
    }
    Some(map)
}

fn parse_type3_code_to_gid_map(doc: &LoDocument, font_dict: &LoDictionary) -> PdfCodeToGlyphMap {
    let Some(items) = font_dict
        .get(b"Encoding")
        .ok()
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| object.as_dict().ok())
        .and_then(|dict| dict.get(b"Differences").ok())
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| object.as_array().ok())
    else {
        return PdfCodeToGlyphMap::None;
    };

    let mut table = vec![0u16; 256];
    let mut code = 0u16;
    let mut mapped = false;
    for item in items {
        if let Some(value) = resolved_obj_to_u16(doc, item) {
            code = value;
            continue;
        }
        let glyph_id = resolve_object(doc, item)
            .ok()
            .and_then(|object| object.as_name().ok())
            .and_then(|name| std::str::from_utf8(name).ok())
            .and_then(|name| name.strip_prefix('g'))
            .filter(|hex| hex.len() == 4 && hex.chars().all(|ch| ch.is_ascii_hexdigit()))
            .and_then(|hex| u16::from_str_radix(hex, 16).ok());
        if let (Some(glyph_id), Some(slot)) = (glyph_id, table.get_mut(code as usize)) {
            *slot = glyph_id;
            mapped = true;
        }
        code = code.saturating_add(1);
    }

    if mapped {
        PdfCodeToGlyphMap::Table(table)
    } else {
        PdfCodeToGlyphMap::None
    }
}

fn parse_simple_font_metrics(doc: &LoDocument, font_dict: &LoDictionary) -> PdfFontMetrics {
    let mut default_width = 500.0f32;
    if let Ok(descriptor_obj) = font_dict.get(b"FontDescriptor") {
        if let Some(descriptor_dict) = resolve_object(doc, descriptor_obj)
            .ok()
            .and_then(|obj| obj.as_dict().ok())
        {
            if let Ok(missing_obj) = descriptor_dict.get(b"MissingWidth") {
                if let Some(missing) = resolved_obj_to_f32(doc, missing_obj) {
                    default_width = missing.max(0.0);
                }
            }
        }
    }

    let first_char = font_dict
        .get(b"FirstChar")
        .ok()
        .and_then(|obj| resolved_obj_to_u16(doc, obj))
        .unwrap_or(0u16);
    let mut widths = HashMap::new();
    if let Ok(widths_obj) = font_dict.get(b"Widths") {
        if let Some(width_arr) = resolve_object(doc, widths_obj)
            .ok()
            .and_then(|obj| obj.as_array().ok())
        {
            for (idx, width_obj) in width_arr.iter().enumerate() {
                let Some(width) = resolved_obj_to_f32(doc, width_obj) else {
                    continue;
                };
                let Ok(offset) = u16::try_from(idx) else {
                    break;
                };
                let Some(code) = first_char.checked_add(offset) else {
                    break;
                };
                widths.insert(code, width.max(0.0));
            }
        }
    }

    let single_byte_text_encoding = parse_simple_font_text_encoding(doc, font_dict);
    let single_byte_code_map =
        parse_simple_font_code_map(doc, font_dict, single_byte_text_encoding);

    let mut metrics = PdfFontMetrics {
        default_width,
        widths,
        code_encoding: PdfCharCodeWidthEncoding::SingleByte,
        single_byte_text_encoding,
        single_byte_code_map,
        standard14: false,
    };
    apply_base14_metrics(doc, font_dict, &mut metrics);
    metrics
}

fn apply_base14_metrics(doc: &LoDocument, font_dict: &LoDictionary, metrics: &mut PdfFontMetrics) {
    let subtype = font_dict
        .get(b"Subtype")
        .ok()
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| object.as_name().ok());
    if subtype != Some(b"Type1".as_slice()) {
        return;
    }
    let name = font_dict
        .get(b"BaseFont")
        .ok()
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| object.as_name().ok())
        .map(name_bytes_to_string)
        .map(|name| normalize_pdf_font_name(&name));
    let Some(font) = name.as_deref().and_then(crate::base14_metrics::font) else {
        return;
    };
    // An embedded replacement program must keep its own widths and encoding.
    let embedded = font_dict
        .get(b"FontDescriptor")
        .ok()
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| object.as_dict().ok())
        .is_some_and(|descriptor| {
            [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
                .iter()
                .any(|key| descriptor.get(key).is_ok())
        });
    if embedded {
        return;
    }
    metrics.standard14 = true;
    let encoding = font_dict
        .get(b"Encoding")
        .ok()
        .and_then(|object| resolve_object(doc, object).ok())
        .and_then(|object| {
            object.as_name().ok().or_else(|| {
                object
                    .as_dict()
                    .ok()
                    .and_then(|dictionary| dictionary.get(b"BaseEncoding").ok())
                    .and_then(|object| resolve_object(doc, object).ok())
                    .and_then(|object| object.as_name().ok())
            })
        })
        .and_then(PdfSingleByteTextEncoding::from_pdf_name);
    let differences = parse_simple_font_glyph_names(doc, font_dict);
    let use_standard_widths = font_dict.get(b"Widths").is_err();
    for code in u8::MIN..=u8::MAX {
        let glyph = if let Some(name) = differences.get(&code) {
            font.glyph_by_name(name)
        } else if let Some(encoding) = encoding {
            encoding
                .decode_byte(code)
                .and_then(|ch| font.glyph_by_unicode(ch))
        } else {
            font.builtin_glyph(code)
        };
        // Respect the font's built-in encoding (including Symbol and ZapfDingbats)
        // and explicit Differences. Undefined glyphs must not inherit a Latin letter.
        metrics
            .single_byte_code_map
            .insert(code, glyph.map_or("", |glyph| glyph.text).to_string());
        if use_standard_widths {
            if let Some(glyph) = glyph {
                metrics
                    .widths
                    .insert(u16::from(code), f32::from(glyph.width));
            }
        }
    }
}

fn parse_simple_font_text_encoding(
    doc: &LoDocument,
    font_dict: &LoDictionary,
) -> PdfSingleByteTextEncoding {
    let encoding_obj = match font_dict.get(b"Encoding") {
        Ok(obj) => obj,
        Err(_) => return PdfSingleByteTextEncoding::default(),
    };
    let resolved = match resolve_object(doc, encoding_obj) {
        Ok(obj) => obj,
        Err(_) => return PdfSingleByteTextEncoding::default(),
    };

    if let Ok(name) = resolved.as_name() {
        return PdfSingleByteTextEncoding::from_pdf_name(name).unwrap_or_default();
    }

    if let Ok(dict) = resolved.as_dict() {
        if let Ok(base) = dict.get(b"BaseEncoding") {
            if let Ok(base_name_obj) = resolve_object(doc, base) {
                if let Ok(base_name) = base_name_obj.as_name() {
                    if let Some(encoding) = PdfSingleByteTextEncoding::from_pdf_name(base_name) {
                        return encoding;
                    }
                }
            }
        }
    }

    PdfSingleByteTextEncoding::default()
}

fn parse_simple_font_code_map(
    doc: &LoDocument,
    font_dict: &LoDictionary,
    _base_encoding: PdfSingleByteTextEncoding,
) -> HashMap<u8, String> {
    parse_simple_font_glyph_names(doc, font_dict)
        .into_iter()
        .filter_map(|(code, name)| glyph_name_to_unicode(&name).map(|text| (code, text)))
        .collect()
}

fn parse_simple_font_glyph_names(
    doc: &LoDocument,
    font_dict: &LoDictionary,
) -> HashMap<u8, Vec<u8>> {
    let encoding_obj = match font_dict.get(b"Encoding") {
        Ok(obj) => obj,
        Err(_) => return HashMap::new(),
    };
    let resolved = match resolve_object(doc, encoding_obj) {
        Ok(obj) => obj,
        Err(_) => return HashMap::new(),
    };
    let dict = match resolved.as_dict() {
        Ok(dict) => dict,
        Err(_) => return HashMap::new(),
    };
    let differences_obj = match dict.get(b"Differences") {
        Ok(obj) => obj,
        Err(_) => return HashMap::new(),
    };
    let diff_items = match resolve_object(doc, differences_obj)
        .ok()
        .and_then(|obj| obj.as_array().ok())
    {
        Some(items) => items,
        None => return HashMap::new(),
    };

    let mut out = HashMap::new();
    let mut code: u16 = 0;
    for item in diff_items {
        if let Some(v) = resolved_obj_to_u16(doc, item) {
            code = v;
            continue;
        }
        let resolved_item = match resolve_object(doc, item) {
            Ok(obj) => obj,
            Err(_) => continue,
        };
        if let Ok(name) = resolved_item.as_name() {
            if code <= u8::MAX as u16 {
                out.insert(code as u8, name.to_vec());
            }
            code = code.saturating_add(1);
        }
    }

    out
}

fn glyph_name_to_unicode(name: &[u8]) -> Option<String> {
    let glyph = std::str::from_utf8(name).ok()?.trim();
    if glyph.is_empty() {
        return None;
    }

    if let Some((base, _suffix)) = glyph.split_once('.') {
        if let Some(mapped) = glyph_name_to_unicode(base.as_bytes()) {
            if glyph.ends_with(".sc") {
                let mut upper = String::with_capacity(mapped.len());
                for ch in mapped.chars() {
                    if ch.is_ascii_lowercase() {
                        upper.push(ch.to_ascii_uppercase());
                    } else {
                        upper.push(ch);
                    }
                }
                return Some(upper);
            }
            return Some(mapped);
        }
    }

    if let Some(hex) = glyph.strip_prefix("uni") {
        if !hex.is_empty() && hex.len() % 4 == 0 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut out = String::new();
            for chunk in hex.as_bytes().chunks_exact(4) {
                let s = std::str::from_utf8(chunk).ok()?;
                let code = u32::from_str_radix(s, 16).ok()?;
                let ch = char::from_u32(code)?;
                if ch == '\u{00A0}' {
                    out.push(' ');
                } else {
                    out.push(ch);
                }
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }

    if let Some(hex) = glyph.strip_prefix('u') {
        if (4..=6).contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Ok(code) = u32::from_str_radix(hex, 16) {
                if let Some(ch) = char::from_u32(code) {
                    if ch == '\u{00A0}' {
                        return Some(" ".to_string());
                    }
                    return Some(ch.to_string());
                }
            }
        }
    }

    if glyph.len() == 1 {
        return Some(glyph.to_string());
    }

    let mapped = match glyph {
        "space" | "nbspace" | "nonbreakingspace" | "uni00A0" => " ",
        "tab" => "\t",
        "fi" => "fi",
        "fl" => "fl",
        "ff" => "ff",
        "ffi" => "ffi",
        "ffl" => "ffl",
        "dotlessi" => "i",
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "period" => ".",
        "comma" => ",",
        "colon" => ":",
        "semicolon" => ";",
        "exclam" => "!",
        "question" => "?",
        "slash" => "/",
        "backslash" => "\\",
        "bar" => "|",
        "hyphen" => "-",
        "endash" => "\u{2013}",
        "emdash" => "\u{2014}",
        "underscore" => "_",
        "plus" => "+",
        "equal" => "=",
        "asterisk" => "*",
        "ampersand" => "&",
        "at" => "@",
        "numbersign" => "#",
        "dollar" => "$",
        "percent" => "%",
        "asciicircum" => "^",
        "asciitilde" => "~",
        "less" => "<",
        "greater" => ">",
        "parenleft" => "(",
        "parenright" => ")",
        "bracketleft" => "[",
        "bracketright" => "]",
        "braceleft" => "{",
        "braceright" => "}",
        "quoteleft" => "\u{2018}",
        "quoteright" | "quotesingle" => "\u{2019}",
        "quotedblleft" => "\u{201C}",
        "quotedblright" | "quotedbl" => "\u{201D}",
        "ellipsis" => "\u{2026}",
        "bullet" => "\u{2022}",
        "copyright" => "\u{00A9}",
        "registered" => "\u{00AE}",
        "trademark" => "\u{2122}",
        "degree" => "\u{00B0}",
        "mu" => "\u{00B5}",
        "section" => "\u{00A7}",
        "paragraph" => "\u{00B6}",
        "germandbls" => "\u{00DF}",
        "AE" => "\u{00C6}",
        "ae" => "\u{00E6}",
        "OE" => "\u{0152}",
        "oe" => "\u{0153}",
        _ => return None,
    };

    Some(mapped.to_string())
}

fn parse_cid_font_widths(doc: &LoDocument, obj: &LoObject) -> HashMap<u16, f32> {
    let mut out = HashMap::new();
    let Some(width_items) = resolve_object(doc, obj)
        .ok()
        .and_then(|resolved| resolved.as_array().ok())
    else {
        return out;
    };

    let mut idx = 0usize;
    while idx < width_items.len() {
        let Some(start_cid) = resolved_obj_to_u16(doc, &width_items[idx]) else {
            idx += 1;
            continue;
        };
        if idx + 1 >= width_items.len() {
            break;
        }

        let next_obj = match resolve_object(doc, &width_items[idx + 1]) {
            Ok(obj) => obj,
            Err(_) => {
                idx += 1;
                continue;
            }
        };

        if let Ok(width_list) = next_obj.as_array() {
            for (offset, width_obj) in width_list.iter().enumerate() {
                let Some(width) = resolved_obj_to_f32(doc, width_obj) else {
                    continue;
                };
                let Ok(step) = u16::try_from(offset) else {
                    break;
                };
                let Some(code) = start_cid.checked_add(step) else {
                    break;
                };
                out.insert(code, width.max(0.0));
            }
            idx += 2;
            continue;
        }

        let Some(end_cid) = resolved_obj_to_u16(doc, &width_items[idx + 1]) else {
            idx += 1;
            continue;
        };
        let Some(width_obj) = width_items.get(idx + 2) else {
            break;
        };
        let Some(width) = resolved_obj_to_f32(doc, width_obj) else {
            idx += 3;
            continue;
        };

        for code in start_cid..=end_cid {
            out.insert(code, width.max(0.0));
            if code == u16::MAX {
                break;
            }
        }
        idx += 3;
    }

    out
}

fn resolved_obj_to_f32(doc: &LoDocument, obj: &LoObject) -> Option<f32> {
    let resolved = resolve_object(doc, obj).ok()?;
    obj_to_f32(resolved)
}

fn resolved_obj_to_u16(doc: &LoDocument, obj: &LoObject) -> Option<u16> {
    let resolved = resolve_object(doc, obj).ok()?;
    if let Ok(v) = resolved.as_i64() {
        return u16::try_from(v).ok();
    }
    let v = obj_to_f32(resolved)?;
    if !(0.0..=(u16::MAX as f32)).contains(&v) {
        return None;
    }
    Some(v.round() as u16)
}

fn resolve_embedded_font_bytes(doc: &LoDocument, font_dict: &LoDictionary) -> Option<Vec<u8>> {
    let subtype = font_dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(name_bytes_to_string)
        .unwrap_or_default();

    if subtype == "Type0" {
        let descendants = font_dict.get(b"DescendantFonts").ok()?.as_array().ok()?;
        let descendant = descendants.first()?;
        let descendant_dict = resolve_object(doc, descendant).ok()?.as_dict().ok()?;
        let descriptor_obj = descendant_dict.get(b"FontDescriptor").ok()?;
        return font_descriptor_file_bytes(doc, descriptor_obj);
    }

    let descriptor_obj = font_dict.get(b"FontDescriptor").ok()?;
    font_descriptor_file_bytes(doc, descriptor_obj)
}

fn font_descriptor_file_bytes(doc: &LoDocument, descriptor_obj: &LoObject) -> Option<Vec<u8>> {
    let descriptor = resolve_object(doc, descriptor_obj).ok()?.as_dict().ok()?;
    for key in [
        b"FontFile2".as_slice(),
        b"FontFile3".as_slice(),
        b"FontFile".as_slice(),
    ] {
        if let Ok(obj) = descriptor.get(key) {
            if let Some(data) = resolve_object(doc, obj)
                .ok()
                .and_then(|o| o.as_stream().ok())
                .and_then(|s| s.get_plain_content().ok())
            {
                if !data.is_empty() {
                    return Some(data);
                }
            }
        }
    }
    None
}

fn page_size_for_id(doc: &LoDocument, id: ObjectId) -> Result<Size, FullBleedError> {
    if let Ok(array) = doc
        .get_page_attribute(id, b"MediaBox")
        .and_then(LoObject::as_array)
    {
        if let Some(size) = parse_media_box_array(array) {
            return Ok(size);
        }
    }
    Ok(Size::letter())
}

fn parse_media_box_array(arr: &[LoObject]) -> Option<Size> {
    if arr.len() < 4 {
        return None;
    }
    let x0 = obj_to_f32(&arr[0])?;
    let y0 = obj_to_f32(&arr[1])?;
    let x1 = obj_to_f32(&arr[2])?;
    let y1 = obj_to_f32(&arr[3])?;
    let width = (x1 - x0).abs().max(1.0);
    let height = (y1 - y0).abs().max(1.0);
    Some(Size {
        width: Pt::from_f32(width),
        height: Pt::from_f32(height),
    })
}

#[derive(Clone, Copy)]
enum RasterDirectColor {
    Gray,
    Rgb,
    Cmyk,
}

impl RasterDirectColor {
    fn channels(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }

    fn rgb_from_bytes(self, bytes: &[u8]) -> Option<(u8, u8, u8)> {
        match self {
            Self::Gray => {
                let v = *bytes.first()?;
                Some((v, v, v))
            }
            Self::Rgb => Some((*bytes.first()?, *bytes.get(1)?, *bytes.get(2)?)),
            Self::Cmyk => {
                let c = (*bytes.first()? as f32) / 255.0;
                let m = (*bytes.get(1)? as f32) / 255.0;
                let y = (*bytes.get(2)? as f32) / 255.0;
                let k = (*bytes.get(3)? as f32) / 255.0;
                let (rf, gf, bf) = cmyk_to_rgb(c, m, y, k);
                Some((
                    (rf.clamp(0.0, 1.0) * 255.0) as u8,
                    (gf.clamp(0.0, 1.0) * 255.0) as u8,
                    (bf.clamp(0.0, 1.0) * 255.0) as u8,
                ))
            }
        }
    }
}

#[derive(Clone)]
enum RasterColorSpace {
    Direct(RasterDirectColor),
    Indexed {
        base: RasterDirectColor,
        lookup: Vec<u8>,
    },
    Separation {
        lookup_rgb: Vec<(u8, u8, u8)>,
    },
}

fn direct_color_from_name(name: &[u8]) -> Option<RasterDirectColor> {
    match name {
        b"DeviceGray" => Some(RasterDirectColor::Gray),
        b"DeviceRGB" => Some(RasterDirectColor::Rgb),
        b"DeviceCMYK" => Some(RasterDirectColor::Cmyk),
        _ => None,
    }
}

fn parse_raster_color_space(doc: &LoDocument, obj: &LoObject) -> Option<RasterColorSpace> {
    let resolved = resolve_object(doc, obj).ok()?;
    match resolved {
        LoObject::Name(name) => {
            let direct = direct_color_from_name(name.as_slice())?;
            Some(RasterColorSpace::Direct(direct))
        }
        LoObject::Array(arr) => parse_raster_color_space_array(doc, arr),
        _ => None,
    }
}

fn parse_raster_color_space_array(doc: &LoDocument, arr: &[LoObject]) -> Option<RasterColorSpace> {
    let head = arr.first()?;
    let head_name = resolve_object(doc, head).ok()?.as_name().ok()?;

    if let Some(direct) = direct_color_from_name(head_name) {
        return Some(RasterColorSpace::Direct(direct));
    }
    if head_name == b"ICCBased" {
        let direct = parse_icc_based_direct_color(doc, arr)?;
        return Some(RasterColorSpace::Direct(direct));
    }
    if head_name == b"Separation" {
        let lookup_rgb = parse_separation_lookup(doc, arr)?;
        return Some(RasterColorSpace::Separation { lookup_rgb });
    }
    if head_name != b"Indexed" {
        return None;
    }
    if arr.len() < 4 {
        return None;
    }

    let base = match parse_raster_color_space(doc, arr.get(1)?)? {
        RasterColorSpace::Direct(mode) => mode,
        RasterColorSpace::Indexed { .. } | RasterColorSpace::Separation { .. } => return None,
    };
    let lookup = lookup_table_bytes(doc, arr.get(3)?)?;
    Some(RasterColorSpace::Indexed { base, lookup })
}

fn parse_separation_lookup(doc: &LoDocument, arr: &[LoObject]) -> Option<Vec<(u8, u8, u8)>> {
    if arr.len() < 4 {
        return None;
    }
    let alternate = match parse_raster_color_space(doc, arr.get(2)?)? {
        RasterColorSpace::Direct(mode) => mode,
        RasterColorSpace::Indexed { .. } | RasterColorSpace::Separation { .. } => return None,
    };
    let tint_obj = arr.get(3)?;
    let (tint_dict, tint_stream_data) = match resolve_object(doc, tint_obj).ok()? {
        LoObject::Dictionary(d) => (d.clone(), None),
        LoObject::Stream(s) => (s.dict.clone(), s.get_plain_content().ok()),
        _ => return None,
    };
    let function_type = tint_dict
        .get(b"FunctionType")
        .ok()
        .and_then(obj_to_f32)
        .map(|v| v.round() as i32)
        .unwrap_or(0);
    match function_type {
        0 => parse_separation_sampled_lookup(alternate, &tint_dict, tint_stream_data.as_deref()),
        2 => parse_separation_exponential_lookup(alternate, &tint_dict),
        _ => None,
    }
}

fn parse_separation_exponential_lookup(
    alternate: RasterDirectColor,
    tint_dict: &LoDictionary,
) -> Option<Vec<(u8, u8, u8)>> {
    let channels = alternate.channels();
    let c0 = tint_dict
        .get(b"C0")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| vec![0.0; channels]);
    let c1 = tint_dict
        .get(b"C1")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| vec![1.0; channels]);
    let n = tint_dict
        .get(b"N")
        .ok()
        .and_then(obj_to_f32)
        .unwrap_or(1.0)
        .max(0.001);

    let mut lookup = Vec::with_capacity(256);
    for i in 0..=255u16 {
        let t = (i as f32) / 255.0;
        let t = t.powf(n);
        let mut comps = vec![0.0f32; channels];
        for j in 0..channels {
            let c0v = c0.get(j).copied().unwrap_or(0.0);
            let c1v = c1.get(j).copied().unwrap_or(1.0);
            comps[j] = (c0v + t * (c1v - c0v)).clamp(0.0, 1.0);
        }
        let rgb = match alternate {
            RasterDirectColor::Gray => {
                let v = (comps[0].clamp(0.0, 1.0) * 255.0) as u8;
                (v, v, v)
            }
            RasterDirectColor::Rgb => (
                (comps[0].clamp(0.0, 1.0) * 255.0) as u8,
                (comps[1].clamp(0.0, 1.0) * 255.0) as u8,
                (comps[2].clamp(0.0, 1.0) * 255.0) as u8,
            ),
            RasterDirectColor::Cmyk => {
                let (rf, gf, bf) = cmyk_to_rgb(comps[0], comps[1], comps[2], comps[3]);
                (
                    (rf.clamp(0.0, 1.0) * 255.0) as u8,
                    (gf.clamp(0.0, 1.0) * 255.0) as u8,
                    (bf.clamp(0.0, 1.0) * 255.0) as u8,
                )
            }
        };
        lookup.push(rgb);
    }
    Some(lookup)
}

fn parse_separation_sampled_lookup(
    alternate: RasterDirectColor,
    tint_dict: &LoDictionary,
    sample_data: Option<&[u8]>,
) -> Option<Vec<(u8, u8, u8)>> {
    let sample_data = sample_data?;
    let bits_per_sample = tint_dict
        .get(b"BitsPerSample")
        .ok()
        .and_then(obj_to_f32)
        .map(|v| v.round() as u8)
        .unwrap_or(8);
    if bits_per_sample == 0 || bits_per_sample > 16 {
        return None;
    }
    let size = tint_dict.get(b"Size").ok().and_then(parse_f32_array)?;
    let sample_count = size
        .first()
        .copied()
        .map(|v| v.round() as i64)
        .and_then(|v| usize::try_from(v).ok())?;
    if sample_count < 2 {
        return None;
    }

    let channels = alternate.channels();
    let domain = tint_dict
        .get(b"Domain")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| vec![0.0, 1.0]);
    let (domain_min, domain_max) = if domain.len() >= 2 {
        (domain[0], domain[1])
    } else {
        (0.0, 1.0)
    };
    let encode = tint_dict
        .get(b"Encode")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| vec![0.0, (sample_count.saturating_sub(1)) as f32]);
    let (encode_min, encode_max) = if encode.len() >= 2 {
        (encode[0], encode[1])
    } else {
        (0.0, (sample_count.saturating_sub(1)) as f32)
    };
    let range = tint_dict
        .get(b"Range")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| vec![0.0, 1.0].repeat(channels));
    let decode = tint_dict
        .get(b"Decode")
        .ok()
        .and_then(parse_f32_array)
        .unwrap_or_else(|| range.clone());
    if decode.len() < channels.saturating_mul(2) {
        return None;
    }

    let total_values = sample_count.saturating_mul(channels);
    let mut decoded_samples = Vec::with_capacity(total_values);
    let mut bit_cursor = 0usize;
    let max_raw = (1u32 << bits_per_sample) - 1;
    if max_raw == 0 {
        return None;
    }
    for value_idx in 0..total_values {
        let raw = read_bits(sample_data, &mut bit_cursor, bits_per_sample)? as u32;
        let normalized = (raw as f32) / (max_raw as f32);
        let decode_pair = value_idx % channels;
        let dmin = decode[decode_pair * 2];
        let dmax = decode[decode_pair * 2 + 1];
        let mut value = dmin + normalized * (dmax - dmin);
        if let Some((rmin, rmax)) = range_pair(&range, decode_pair) {
            let lo = rmin.min(rmax);
            let hi = rmin.max(rmax);
            value = value.clamp(lo, hi);
        }
        decoded_samples.push(value);
    }

    let mut lookup = Vec::with_capacity(256);
    let domain_span = (domain_max - domain_min).abs().max(1e-6);
    let encode_lo = encode_min.min(encode_max);
    let encode_hi = encode_min.max(encode_max);
    for tint_idx in 0..=255u16 {
        let tint = (tint_idx as f32) / 255.0;
        let mut encoded = encode_min
            + ((tint - domain_min) / domain_span).clamp(0.0, 1.0) * (encode_max - encode_min);
        encoded = encoded.clamp(encode_lo, encode_hi);
        let i0 = encoded
            .floor()
            .clamp(0.0, (sample_count.saturating_sub(1)) as f32) as usize;
        let i1 = (i0 + 1).min(sample_count.saturating_sub(1));
        let frac = (encoded - (i0 as f32)).clamp(0.0, 1.0);

        let mut comps = vec![0.0f32; channels];
        for (j, comp) in comps.iter_mut().enumerate().take(channels) {
            let v0 = decoded_samples[i0.saturating_mul(channels).saturating_add(j)];
            let v1 = decoded_samples[i1.saturating_mul(channels).saturating_add(j)];
            *comp = (v0 + (v1 - v0) * frac).clamp(0.0, 1.0);
        }
        let rgb = match alternate {
            RasterDirectColor::Gray => {
                let v = (comps[0] * 255.0) as u8;
                (v, v, v)
            }
            RasterDirectColor::Rgb => (
                (comps[0] * 255.0) as u8,
                (comps[1] * 255.0) as u8,
                (comps[2] * 255.0) as u8,
            ),
            RasterDirectColor::Cmyk => {
                let (rf, gf, bf) = cmyk_to_rgb(comps[0], comps[1], comps[2], comps[3]);
                (
                    (rf.clamp(0.0, 1.0) * 255.0) as u8,
                    (gf.clamp(0.0, 1.0) * 255.0) as u8,
                    (bf.clamp(0.0, 1.0) * 255.0) as u8,
                )
            }
        };
        lookup.push(rgb);
    }

    Some(lookup)
}

fn range_pair(range: &[f32], output_idx: usize) -> Option<(f32, f32)> {
    let lo = *range.get(output_idx.saturating_mul(2))?;
    let hi = *range.get(output_idx.saturating_mul(2).saturating_add(1))?;
    Some((lo, hi))
}

fn parse_f32_array(obj: &LoObject) -> Option<Vec<f32>> {
    let arr = obj.as_array().ok()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(obj_to_f32(item)?);
    }
    Some(out)
}

fn parse_icc_based_direct_color(doc: &LoDocument, arr: &[LoObject]) -> Option<RasterDirectColor> {
    let profile_obj = arr.get(1)?;
    let profile_stream = resolve_object(doc, profile_obj).ok()?.as_stream().ok()?;
    let n = profile_stream
        .dict
        .get(b"N")
        .ok()
        .and_then(obj_to_f32)
        .map(|v| v.round() as i32)?;
    match n {
        1 => Some(RasterDirectColor::Gray),
        3 => Some(RasterDirectColor::Rgb),
        4 => Some(RasterDirectColor::Cmyk),
        _ => {
            if let Ok(alt_obj) = profile_stream.dict.get(b"Alternate") {
                let alt = parse_raster_color_space(doc, alt_obj)?;
                match alt {
                    RasterColorSpace::Direct(mode) => Some(mode),
                    RasterColorSpace::Indexed { .. } | RasterColorSpace::Separation { .. } => None,
                }
            } else {
                None
            }
        }
    }
}

fn lookup_table_bytes(doc: &LoDocument, obj: &LoObject) -> Option<Vec<u8>> {
    let resolved = resolve_object(doc, obj).ok()?;
    match resolved {
        LoObject::String(bytes, _) => Some(bytes.clone()),
        LoObject::Stream(stream) => stream.get_plain_content().ok(),
        _ => None,
    }
}

fn image_stream_to_data_uri(doc: &LoDocument, stream: &LoStream) -> Option<String> {
    let filters = stream.filters().unwrap_or_default();
    let has_dct = filters.iter().any(|f| *f == b"DCTDecode");
    if has_dct {
        return Some(data_uri("image/jpeg", stream.content.as_slice()));
    }

    if filters.is_empty() {
        if let Ok(fmt) = crate::image_native::guess_format(&stream.content) {
            let mime = match fmt {
                crate::image_native::ImageFormat::Png => Some("image/png"),
                crate::image_native::ImageFormat::Jpeg => Some("image/jpeg"),
            }?;
            return Some(data_uri(mime, stream.content.as_slice()));
        }
    }

    let plain = stream.get_plain_content().ok()?;

    if let Some(uri) = raw_image_data_to_png_uri(doc, stream, &plain) {
        return Some(uri);
    }

    if let Ok(fmt) = crate::image_native::guess_format(&plain) {
        let mime = match fmt {
            crate::image_native::ImageFormat::Png => Some("image/png"),
            crate::image_native::ImageFormat::Jpeg => Some("image/jpeg"),
        }?;
        return Some(data_uri(mime, plain.as_slice()));
    }

    None
}

// Each PDF image scanline starts on a byte boundary. Decode image and
// soft-mask samples with the same packing rules, discarding row padding.
fn decode_image_samples<const N: usize>(
    doc: &LoDocument,
    stream: &LoStream,
    plain: &[u8],
    pixel: impl Fn(u8, u8, u8) -> [u8; N],
) -> Option<(u32, u32, Vec<u8>)> {
    let width = stream
        .dict
        .get(b"Width")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .and_then(|v| u32::try_from(v).ok())?;
    let height = stream
        .dict
        .get(b"Height")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .and_then(|v| u32::try_from(v).ok())?;
    let bpc = stream
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(obj_to_f32)
        .map(|v| v.round() as u8)
        .unwrap_or(8u8);
    if bpc == 0 || bpc > 8 {
        return None;
    }

    let color_space = match stream.dict.get(b"ColorSpace") {
        Ok(obj) => parse_raster_color_space(doc, obj)?,
        Err(_) => RasterColorSpace::Direct(RasterDirectColor::Gray),
    };
    let channels = match &color_space {
        RasterColorSpace::Direct(mode) => mode.channels(),
        RasterColorSpace::Indexed { .. } | RasterColorSpace::Separation { .. } => 1,
    };
    let row_bytes = (width as usize)
        .checked_mul(channels)?
        .checked_mul(usize::from(bpc))?
        .div_ceil(8);
    if row_bytes == 0 || height == 0 {
        return None;
    }
    let rows = plain.get(..row_bytes.checked_mul(height as usize)?)?;
    let mut output = Vec::with_capacity(crate::image_native::image_buffer_len(width, height, N)?);
    for row in rows.chunks_exact(row_bytes) {
        let mut cursor = 0;
        for _ in 0..width {
            let (r, g, b) = match &color_space {
                RasterColorSpace::Direct(mode) => {
                    let mut samples = [0u8; 4];
                    for sample in &mut samples[..channels] {
                        *sample = read_packed_sample(row, &mut cursor, bpc)?;
                    }
                    mode.rgb_from_bytes(&samples[..channels])?
                }
                RasterColorSpace::Indexed { base, lookup } => {
                    // Palette indices are integers, not intensities scaled to 255.
                    let index = usize::from(read_bits(row, &mut cursor, bpc)?);
                    let n = base.channels();
                    let start = index * n;
                    base.rgb_from_bytes(lookup.get(start..start + n)?)?
                }
                RasterColorSpace::Separation { lookup_rgb } => {
                    let value = read_packed_sample(row, &mut cursor, bpc)?;
                    *lookup_rgb.get(usize::from(value))?
                }
            };
            output.extend_from_slice(&pixel(r, g, b));
        }
    }
    Some((width, height, output))
}

fn raw_image_data_to_png_uri(doc: &LoDocument, stream: &LoStream, plain: &[u8]) -> Option<String> {
    let (width, height, mut rgba) =
        decode_image_samples(doc, stream, plain, |r, g, b| [r, g, b, 255])?;

    if let Ok(smask_obj) = stream.dict.get(b"SMask") {
        if let Some(alpha) = decode_soft_mask_alpha(doc, smask_obj, width, height) {
            for (idx, a) in alpha.iter().copied().enumerate() {
                let alpha_idx = idx.saturating_mul(4).saturating_add(3);
                if alpha_idx < rgba.len() {
                    rgba[alpha_idx] = a;
                }
            }
        }
    }

    let png = crate::image_native::encode_png_rgba8(&rgba, width, height).ok()?;
    Some(data_uri("image/png", &png))
}

fn decode_soft_mask_alpha(
    doc: &LoDocument,
    smask_obj: &LoObject,
    target_width: u32,
    target_height: u32,
) -> Option<Vec<u8>> {
    let smask = resolve_object(doc, smask_obj).ok()?.as_stream().ok()?;
    let plain = smask.get_plain_content().ok()?;
    let (width, height, alpha) = decode_image_samples(doc, smask, &plain, |r, g, b| {
        [((u16::from(r) + u16::from(g) + u16::from(b)) / 3) as u8]
    })?;

    if width == target_width && height == target_height {
        return Some(alpha);
    }
    Some(resize_alpha_nearest(
        &alpha,
        width,
        height,
        target_width,
        target_height,
    ))
}

fn resize_alpha_nearest(
    src: &[u8],
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> Vec<u8> {
    if src_width == 0 || src_height == 0 || dst_width == 0 || dst_height == 0 {
        return Vec::new();
    }
    let mut out = vec![255u8; (dst_width as usize).saturating_mul(dst_height as usize)];
    for y in 0..dst_height {
        let sy = ((y as u64).saturating_mul(src_height as u64) / (dst_height as u64))
            .min((src_height - 1) as u64) as u32;
        for x in 0..dst_width {
            let sx = ((x as u64).saturating_mul(src_width as u64) / (dst_width as u64))
                .min((src_width - 1) as u64) as u32;
            let src_idx = (sy as usize)
                .saturating_mul(src_width as usize)
                .saturating_add(sx as usize);
            let dst_idx = (y as usize)
                .saturating_mul(dst_width as usize)
                .saturating_add(x as usize);
            if let (Some(src_px), Some(dst_px)) = (src.get(src_idx).copied(), out.get_mut(dst_idx))
            {
                *dst_px = src_px;
            }
        }
    }
    out
}

fn read_packed_sample(data: &[u8], bit_cursor: &mut usize, bits_per_component: u8) -> Option<u8> {
    let value = read_bits(data, bit_cursor, bits_per_component)?;
    let bits = bits_per_component as u16;
    let max_val = (1u16 << bits) - 1;
    if max_val == 0 {
        return Some(0);
    }
    Some(((value * 255u16) / max_val) as u8)
}

fn read_bits(data: &[u8], bit_cursor: &mut usize, bits_per_component: u8) -> Option<u16> {
    if bits_per_component == 0 || bits_per_component > 16 {
        return None;
    }
    let bits = bits_per_component as usize;
    let mut value = 0u16;
    for _ in 0..bits {
        let byte_idx = *bit_cursor / 8;
        let bit_idx = 7usize.saturating_sub(*bit_cursor % 8);
        let src = *data.get(byte_idx)?;
        let bit = (src >> bit_idx) & 1;
        value = (value << 1) | (bit as u16);
        *bit_cursor += 1;
    }
    Some(value)
}

fn decode_content_with_fallback(bytes: &[u8]) -> Result<Content, FullBleedError> {
    match Content::decode(bytes) {
        Ok(content) => Ok(content),
        Err(primary_err) => {
            if let Some(stripped) = strip_inline_images(bytes) {
                if let Ok(content) = Content::decode(&stripped) {
                    return Ok(content);
                }
            }
            Err(pdf_err(primary_err))
        }
    }
}

fn strip_inline_images(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.windows(2).any(|w| w == b"BI") {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let mut changed = false;
    while i < bytes.len() {
        if token_at(bytes, i, b"BI") {
            if let Some(end) = find_inline_image_end(bytes, i + 2) {
                out.push(b' ');
                i = end;
                changed = true;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    if changed { Some(out) } else { None }
}

fn find_inline_image_end(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i + 1 < bytes.len() {
        if token_at(bytes, i, b"ID") {
            let mut data_start = i + 2;
            while data_start < bytes.len() && is_pdf_whitespace(bytes[data_start]) {
                data_start += 1;
            }
            let mut k = data_start;
            while k + 1 < bytes.len() {
                if bytes[k] == b'E'
                    && bytes[k + 1] == b'I'
                    && (k == 0 || is_pdf_whitespace(bytes[k - 1]))
                    && (k + 2 >= bytes.len() || is_pdf_separator(bytes[k + 2]))
                {
                    return Some(k + 2);
                }
                k += 1;
            }
            return None;
        }
        i += 1;
    }
    None
}

fn token_at(bytes: &[u8], idx: usize, token: &[u8]) -> bool {
    if idx + token.len() > bytes.len() {
        return false;
    }
    if &bytes[idx..(idx + token.len())] != token {
        return false;
    }
    let prev_ok = idx == 0 || is_pdf_separator(bytes[idx - 1]);
    let next_ok = idx + token.len() >= bytes.len() || is_pdf_separator(bytes[idx + token.len()]);
    prev_ok && next_ok
}

fn is_pdf_whitespace(b: u8) -> bool {
    matches!(b, 0x00 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

fn is_pdf_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_pdf_separator(b: u8) -> bool {
    is_pdf_whitespace(b) || is_pdf_delimiter(b)
}

fn parse_matrix_object(obj: &LoObject) -> Option<Matrix> {
    let arr = obj.as_array().ok()?;
    if arr.len() < 6 {
        return None;
    }
    Some(Matrix::from_operands(
        obj_to_f32(&arr[0])?,
        obj_to_f32(&arr[1])?,
        obj_to_f32(&arr[2])?,
        obj_to_f32(&arr[3])?,
        obj_to_f32(&arr[4])?,
        obj_to_f32(&arr[5])?,
    ))
}

fn resolve_object<'a>(
    doc: &'a LoDocument,
    mut obj: &'a LoObject,
) -> Result<&'a LoObject, FullBleedError> {
    for _ in 0..128 {
        match obj {
            LoObject::Reference(id) => {
                obj = doc.get_object(*id).map_err(pdf_err)?;
            }
            _ => return Ok(obj),
        }
    }
    Err(FullBleedError::InvalidConfiguration(
        "pdf raster error: cyclic or excessively deep object reference".to_string(),
    ))
}

fn resolve_dict(doc: &LoDocument, obj: &LoObject) -> Result<LoDictionary, FullBleedError> {
    let resolved = resolve_object(doc, obj)?;
    match resolved {
        LoObject::Dictionary(d) => Ok(d.clone()),
        _ => Ok(LoDictionary::new()),
    }
}

fn op_name(op: &Operation, idx: usize) -> Option<String> {
    let obj = op.operands.get(idx)?;
    let name = obj.as_name().ok()?;
    Some(name_bytes_to_string(name))
}

fn op_f32(op: &Operation, idx: usize) -> Option<f32> {
    obj_to_f32(op.operands.get(idx)?)
}

fn op_i64(op: &Operation, idx: usize) -> Option<i64> {
    op.operands.get(idx)?.as_i64().ok()
}

fn op_f32_2(op: &Operation) -> Option<[f32; 2]> {
    Some([op_f32(op, 0)?, op_f32(op, 1)?])
}

fn op_f32_3(op: &Operation) -> Option<[f32; 3]> {
    Some([op_f32(op, 0)?, op_f32(op, 1)?, op_f32(op, 2)?])
}

fn op_f32_4(op: &Operation) -> Option<[f32; 4]> {
    Some([
        op_f32(op, 0)?,
        op_f32(op, 1)?,
        op_f32(op, 2)?,
        op_f32(op, 3)?,
    ])
}

fn op_f32_6(op: &Operation) -> Option<[f32; 6]> {
    Some([
        op_f32(op, 0)?,
        op_f32(op, 1)?,
        op_f32(op, 2)?,
        op_f32(op, 3)?,
        op_f32(op, 4)?,
        op_f32(op, 5)?,
    ])
}

fn op_numeric_operands(op: &Operation) -> Vec<f32> {
    let mut out = Vec::new();
    for operand in &op.operands {
        if let Some(v) = obj_to_f32(operand) {
            out.push(v);
        }
    }
    out
}

fn resolve_named_color_space(resources: &PdfResources, name: &str) -> Option<RasterColorSpace> {
    if let Some(mode) = direct_color_from_space_name(name) {
        return Some(RasterColorSpace::Direct(mode));
    }
    resources.color_spaces.get(name).cloned()
}

fn direct_color_from_space_name(name: &str) -> Option<RasterDirectColor> {
    match name {
        "DeviceGray" | "G" => Some(RasterDirectColor::Gray),
        "DeviceRGB" | "RGB" => Some(RasterDirectColor::Rgb),
        "DeviceCMYK" | "CMYK" => Some(RasterDirectColor::Cmyk),
        _ => None,
    }
}

fn color_from_components_in_space(
    components: &[f32],
    color_space: Option<&RasterColorSpace>,
) -> Option<Color> {
    match color_space {
        Some(RasterColorSpace::Direct(mode)) => color_from_direct_components(*mode, components),
        Some(RasterColorSpace::Indexed { base, lookup }) => {
            color_from_indexed_components(*base, lookup, components)
        }
        Some(RasterColorSpace::Separation { lookup_rgb }) => {
            color_from_separation_components(lookup_rgb, components)
        }
        None => color_from_components(components),
    }
}

fn color_from_direct_components(mode: RasterDirectColor, components: &[f32]) -> Option<Color> {
    match mode {
        RasterDirectColor::Gray => {
            let gray = components.first().copied()?.clamp(0.0, 1.0);
            Some(Color::rgb(gray, gray, gray))
        }
        RasterDirectColor::Rgb => Some(Color::rgb(
            components.first().copied()?.clamp(0.0, 1.0),
            components.get(1).copied()?.clamp(0.0, 1.0),
            components.get(2).copied()?.clamp(0.0, 1.0),
        )),
        RasterDirectColor::Cmyk => {
            let c = components.first().copied()?.clamp(0.0, 1.0);
            let m = components.get(1).copied()?.clamp(0.0, 1.0);
            let y = components.get(2).copied()?.clamp(0.0, 1.0);
            let k = components.get(3).copied()?.clamp(0.0, 1.0);
            let (r, g, b) = cmyk_to_rgb(c, m, y, k);
            Some(Color::rgb(r, g, b))
        }
    }
}

fn color_from_indexed_components(
    base: RasterDirectColor,
    lookup: &[u8],
    components: &[f32],
) -> Option<Color> {
    let channels = base.channels();
    if channels == 0 || lookup.is_empty() || lookup.len() < channels {
        return None;
    }
    let sample = components.first().copied()?;
    let max_index = (lookup.len() / channels).saturating_sub(1);
    let idx = index_component_to_table_index(sample, max_index);
    let offset = idx.saturating_mul(channels);
    let (r, g, b) = base.rgb_from_bytes(lookup.get(offset..(offset + channels))?)?;
    Some(color_from_rgb8(r, g, b))
}

fn color_from_separation_components(
    lookup_rgb: &[(u8, u8, u8)],
    components: &[f32],
) -> Option<Color> {
    let sample = components.first().copied()?;
    let max_index = lookup_rgb.len().saturating_sub(1);
    let idx = index_component_to_table_index(sample, max_index);
    let (r, g, b) = *lookup_rgb.get(idx)?;
    Some(color_from_rgb8(r, g, b))
}

fn index_component_to_table_index(component: f32, max_index: usize) -> usize {
    if max_index == 0 {
        return 0;
    }
    let maxf = max_index as f32;
    let clamped = if component <= 1.0 {
        component.clamp(0.0, 1.0) * maxf
    } else {
        component.clamp(0.0, maxf)
    };
    clamped.round() as usize
}

fn color_from_rgb8(r: u8, g: u8, b: u8) -> Color {
    Color::rgb((r as f32) / 255.0, (g as f32) / 255.0, (b as f32) / 255.0)
}

fn color_from_components(components: &[f32]) -> Option<Color> {
    match components.len() {
        1 => {
            let g = components[0].clamp(0.0, 1.0);
            Some(Color::rgb(g, g, g))
        }
        3 => Some(Color::rgb(
            components[0].clamp(0.0, 1.0),
            components[1].clamp(0.0, 1.0),
            components[2].clamp(0.0, 1.0),
        )),
        4 => {
            let (r, g, b) = cmyk_to_rgb(components[0], components[1], components[2], components[3]);
            Some(Color::rgb(r, g, b))
        }
        _ => None,
    }
}

fn obj_to_f32(obj: &LoObject) -> Option<f32> {
    if let Ok(v) = obj.as_float() {
        return Some(v);
    }
    obj.as_i64().ok().map(|v| v as f32)
}

fn to_top_left(x_pdf: f32, y_pdf: f32, page_height: f32) -> (f32, f32) {
    (x_pdf, page_height - y_pdf)
}

fn name_bytes_to_string(name: &[u8]) -> String {
    String::from_utf8_lossy(name).to_string()
}

fn normalize_pdf_font_name(name: &str) -> String {
    let trimmed = name
        .trim()
        .trim_start_matches('/')
        .trim_matches('"')
        .trim_matches('\'');
    if let Some((prefix, rest)) = trimmed.split_once('+') {
        if prefix.len() == 6 && prefix.chars().all(|c| c.is_ascii_alphabetic()) {
            return rest.to_string();
        }
    }
    trimmed.to_string()
}

fn parse_fullbleed_type3_font_name(name: &str) -> Option<(String, u32)> {
    let (prefix, strength) = name.rsplit_once("-B")?;
    let strength = strength.parse::<u32>().ok()?;
    let (logical_name, glyph_page) = prefix.rsplit_once("-T3-")?;
    if logical_name.is_empty()
        || glyph_page.len() != 2
        || !glyph_page.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return None;
    }
    Some((logical_name.to_string(), strength))
}

fn parse_to_unicode_cmap(doc: &LoDocument, font_dict: &LoDictionary) -> PdfToUnicodeMap {
    let mut map = PdfToUnicodeMap::default();
    let to_unicode_obj = match font_dict.get(b"ToUnicode") {
        Ok(obj) => obj,
        Err(_) => return map,
    };
    let stream = match resolve_object(doc, to_unicode_obj)
        .ok()
        .and_then(|obj| obj.as_stream().ok())
    {
        Some(s) => s,
        None => return map,
    };
    let bytes = match stream.get_plain_content() {
        Ok(data) => data,
        Err(_) => return map,
    };
    let tokens = tokenize_to_unicode_cmap(&bytes);
    let mut index = 0usize;
    while index < tokens.len() {
        match tokens.get(index) {
            Some(CMapToken::Word(word)) if word == b"beginbfchar" => {
                index += 1;
                while index < tokens.len() && !token_is_word(&tokens[index], b"endbfchar") {
                    match (tokens.get(index), tokens.get(index + 1)) {
                        (Some(CMapToken::Hex(source)), Some(CMapToken::Hex(target))) => {
                            if let Some((code_len, code)) = cmap_source_code(source) {
                                map.insert(code_len, code, hex_bytes_to_unicode(target));
                            }
                            index += 2;
                        }
                        _ => index += 1,
                    }
                }
            }
            Some(CMapToken::Word(word)) if word == b"beginbfrange" => {
                index += 1;
                while index < tokens.len() && !token_is_word(&tokens[index], b"endbfrange") {
                    let (Some(CMapToken::Hex(start_bytes)), Some(CMapToken::Hex(end_bytes))) =
                        (tokens.get(index), tokens.get(index + 1))
                    else {
                        index += 1;
                        continue;
                    };
                    let (Some((code_len, start)), Some((end_len, end))) =
                        (cmap_source_code(start_bytes), cmap_source_code(end_bytes))
                    else {
                        index += 2;
                        continue;
                    };
                    if code_len != end_len || start > end {
                        index += 2;
                        continue;
                    }
                    index += 2;
                    match tokens.get(index) {
                        Some(CMapToken::Hex(target)) => {
                            if let Some(units) = hex_bytes_to_utf16_units(target) {
                                map.ranges.push(PdfUnicodeRange {
                                    code_len,
                                    start,
                                    end,
                                    target: PdfUnicodeRangeTarget::Sequential(units),
                                });
                            }
                            index += 1;
                        }
                        Some(CMapToken::ArrayStart) => {
                            index += 1;
                            let mut values = Vec::new();
                            while index < tokens.len()
                                && !matches!(tokens[index], CMapToken::ArrayEnd)
                            {
                                if let CMapToken::Hex(target) = &tokens[index] {
                                    values.push(hex_bytes_to_unicode(target));
                                }
                                index += 1;
                            }
                            if matches!(tokens.get(index), Some(CMapToken::ArrayEnd)) {
                                index += 1;
                            }
                            if !values.is_empty() {
                                map.ranges.push(PdfUnicodeRange {
                                    code_len,
                                    start,
                                    end,
                                    target: PdfUnicodeRangeTarget::Array(values),
                                });
                            }
                        }
                        _ => index += 1,
                    }
                }
            }
            _ => {}
        }
        index += 1;
    }
    map
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CMapToken {
    Word(Vec<u8>),
    Hex(Vec<u8>),
    ArrayStart,
    ArrayEnd,
}

fn tokenize_to_unicode_cmap(data: &[u8]) -> Vec<CMapToken> {
    let mut output = Vec::new();
    let mut index = 0usize;
    while index < data.len() {
        match data[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b'%' => {
                while index < data.len() && !matches!(data[index], b'\r' | b'\n') {
                    index += 1;
                }
            }
            b'(' => {
                index += 1;
                let mut depth = 1usize;
                while index < data.len() && depth > 0 {
                    match data[index] {
                        b'\\' => index = (index + 2).min(data.len()),
                        b'(' => {
                            depth += 1;
                            index += 1;
                        }
                        b')' => {
                            depth -= 1;
                            index += 1;
                        }
                        _ => index += 1,
                    }
                }
            }
            b'<' if data.get(index + 1) == Some(&b'<') => index += 2,
            b'>' if data.get(index + 1) == Some(&b'>') => index += 2,
            b'<' => {
                let start = index + 1;
                let Some(relative_end) = data[start..].iter().position(|byte| *byte == b'>') else {
                    break;
                };
                let end = start + relative_end;
                if let Some(bytes) = parse_cmap_hex(&data[start..end]) {
                    output.push(CMapToken::Hex(bytes));
                }
                index = end + 1;
            }
            b'[' => {
                output.push(CMapToken::ArrayStart);
                index += 1;
            }
            b']' => {
                output.push(CMapToken::ArrayEnd);
                index += 1;
            }
            _ => {
                let start = index;
                while index < data.len()
                    && !data[index].is_ascii_whitespace()
                    && !matches!(data[index], b'%' | b'(' | b')' | b'<' | b'>' | b'[' | b']')
                {
                    index += 1;
                }
                if index > start {
                    output.push(CMapToken::Word(data[start..index].to_vec()));
                } else {
                    index += 1;
                }
            }
        }
    }
    output
}

fn parse_cmap_hex(token: &[u8]) -> Option<Vec<u8>> {
    let mut nibbles = Vec::new();
    for byte in token {
        if byte.is_ascii_whitespace() {
            continue;
        }
        nibbles.push(match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        });
    }
    if nibbles.len() % 2 != 0 {
        nibbles.push(0);
    }
    let mut bytes = Vec::with_capacity(nibbles.len() / 2);
    for pair in nibbles.chunks_exact(2) {
        bytes.push((pair[0] << 4) | pair[1]);
    }
    Some(bytes)
}

fn token_is_word(token: &CMapToken, expected: &[u8]) -> bool {
    matches!(token, CMapToken::Word(word) if word == expected)
}

fn cmap_source_code(bytes: &[u8]) -> Option<(u8, u32)> {
    let code_len = u8::try_from(bytes.len()).ok()?;
    if !(1..=4).contains(&code_len) {
        return None;
    }
    Some((
        code_len,
        bytes
            .iter()
            .fold(0u32, |code, byte| (code << 8) | u32::from(*byte)),
    ))
}

fn hex_bytes_to_utf16_units(bytes: &[u8]) -> Option<Vec<u16>> {
    if bytes.is_empty() || bytes.len() % 2 != 0 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect(),
    )
}

fn hex_bytes_to_unicode(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if bytes.len() % 2 == 0 {
        return String::from_utf16_lossy(&hex_bytes_to_utf16_units(bytes).unwrap_or_default());
    }
    String::from_utf8_lossy(bytes).to_string()
}

fn data_uri(mime: &str, data: &[u8]) -> String {
    let b64 = crate::base64::encode_standard(data);
    format!("data:{mime};base64,{b64}")
}

fn cmyk_to_rgb(c: f32, m: f32, y: f32, k: f32) -> (f32, f32, f32) {
    let c = c.clamp(0.0, 1.0);
    let m = m.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    let k = k.clamp(0.0, 1.0);
    let r = (1.0 - c) * (1.0 - k);
    let g = (1.0 - m) * (1.0 - k);
    let b = (1.0 - y) * (1.0 - k);
    (r, g, b)
}

fn pdf_err(err: crate::pdf_native::Error) -> FullBleedError {
    FullBleedError::InvalidConfiguration(format!("pdf raster error: {err}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_native::{Dictionary as LoDictionary, Stream as LoStream, dictionary};
    use crate::{
        ComposePagePlan, TemplateAsset, TemplateCatalog, compose_overlay_with_template_catalog,
    };

    fn write_text_pdf(path: &Path, fill_rgb: (f32, f32, f32), text: &str, width: i64, height: i64) {
        let mut doc = LoDocument::with_version("1.7");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content = format!(
            "{} {} {} rg\n0 0 {} {} re\nf\n0 0 0 rg\nBT\n/F1 18 Tf\n36 {} Td\n({}) Tj\nET\n",
            fill_rgb.0,
            fill_rgb.1,
            fill_rgb.2,
            width,
            height,
            height - 40,
            text
        )
        .into_bytes();
        let content_id = doc.add_object(LoStream::new(LoDictionary::new(), content));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), width.into(), height.into()],
        });
        let pages = dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        };
        doc.objects.insert(pages_id, LoObject::Dictionary(pages));
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.compress();
        doc.save(path).expect("save");
    }

    fn has_non_white_pixel(img: &crate::image_native::RgbaImage) -> bool {
        img.pixels().any(|p| {
            let [r, g, b, _a] = p.0;
            !(r == 255 && g == 255 && b == 255)
        })
    }

    fn non_white_bounds(img: &crate::image_native::RgbaImage) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut found = false;
        for (x, y, px) in img.enumerate_pixels() {
            let [r, g, b, _a] = px.0;
            if r == 255 && g == 255 && b == 255 {
                continue;
            }
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if found {
            Some((min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    #[test]
    fn pdf_raster_smoke_text_and_fill() {
        let temp_dir = std::env::temp_dir().join(format!(
            "fullbleed_pdf_raster_smoke_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("mkdir");
        let pdf_path = temp_dir.join("page.pdf");
        write_text_pdf(&pdf_path, (0.8, 0.9, 1.0), "HELLO", 612, 792);

        let pages = pdf_path_to_png_pages(&pdf_path, 120, None, true).expect("raster");
        assert_eq!(pages.len(), 1);
        let img = crate::image_native::load_from_memory(&pages[0])
            .expect("png")
            .into_rgba8();
        assert!(has_non_white_pixel(&img));
    }

    #[test]
    fn pdf_raster_compose_includes_template_background() {
        let temp_dir = std::env::temp_dir().join(format!(
            "fullbleed_pdf_raster_compose_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("mkdir");
        let template = temp_dir.join("template.pdf");
        let overlay = temp_dir.join("overlay.pdf");
        let composed = temp_dir.join("composed.pdf");

        write_text_pdf(&template, (0.0, 0.0, 1.0), "TPL", 612, 792);
        write_text_pdf(&overlay, (1.0, 1.0, 1.0), "OVL", 612, 792);

        let mut catalog = TemplateCatalog::default();
        catalog
            .insert(TemplateAsset {
                template_id: "tpl-blue".to_string(),
                pdf_path: template.clone(),
                sha256: None,
                page_count: None,
            })
            .expect("insert tpl");

        let plan = vec![ComposePagePlan {
            template_id: "tpl-blue".to_string(),
            template_page_index: 0,
            overlay_page_index: 0,
            dx: 0.0,
            dy: 0.0,
        }];
        compose_overlay_with_template_catalog(&catalog, &overlay, &composed, &plan)
            .expect("compose");

        let pages = pdf_path_to_png_pages(&composed, 120, None, true).expect("raster composed");
        assert_eq!(pages.len(), 1);
        let img = crate::image_native::load_from_memory(&pages[0])
            .expect("png")
            .into_rgba8();
        let px = img.get_pixel(10, 10).0;
        assert!(
            px[2] > 180,
            "expected blue template background, got {:?}",
            px
        );
    }

    #[test]
    fn pdf_raster_handles_t_star_line_advance() {
        let temp_dir = std::env::temp_dir().join(format!(
            "fullbleed_pdf_raster_tstar_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("mkdir");
        let pdf_path = temp_dir.join("tstar.pdf");

        let mut doc = LoDocument::with_version("1.7");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content =
            b"0 0 0 rg\nBT\n/F1 20 Tf\n18 TL\n36 720 Td\n(LINE1) Tj\nT*\n(LINE2) Tj\nET\n".to_vec();
        let content_id = doc.add_object(LoStream::new(LoDictionary::new(), content));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        let pages = dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        };
        doc.objects.insert(pages_id, LoObject::Dictionary(pages));
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.compress();
        doc.save(&pdf_path).expect("save");

        let pages = pdf_path_to_png_pages(&pdf_path, 144, None, true).expect("raster");
        assert_eq!(pages.len(), 1);
        let img = crate::image_native::load_from_memory(&pages[0])
            .expect("png")
            .into_rgba8();
        let (_min_x, min_y, _max_x, max_y) = non_white_bounds(&img).expect("ink bounds");
        let span = max_y.saturating_sub(min_y);
        assert!(
            span >= 30,
            "expected multiline vertical span from T* advance, got {span}"
        );
    }

    #[test]
    fn collapsed_image_transforms_leave_no_commands() {
        for ctm in [
            Matrix::from_operands(0.0, 0.0, 0.0, 4.0, 0.0, 0.0),
            Matrix::from_operands(1.0, 2.0, 2.0, 4.0, 0.0, 0.0),
            Matrix::translation(f32::INFINITY, 0.0),
        ] {
            let mut commands = Vec::new();
            emit_image(&mut commands, ctm, 100.0, String::new());
            assert!(commands.is_empty());
        }
    }

    #[test]
    fn finalized_preview_respects_image_transforms_and_clipping() {
        let mut doc = LoDocument::with_version("1.7");
        let pages = doc.new_object_id();
        // Each quadrant identifies a source corner, including reflections.
        let image = doc.add_object(LoStream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image",
                "Width" => 2, "Height" => 2,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
            },
            vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0],
        ));
        let contents = doc.add_object(LoStream::new(
            LoDictionary::new(),
            b"q 0 32 -32 0 40 60 cm /Im Do Q
              q -32 0 0 32 80 60 cm /Im Do Q
              q 32 0 0 -32 88 92 cm /Im Do Q
              q 32 0 24 32 4 8 cm /Im Do Q
              q 72 8 16 32 re W n 0 32 -32 0 88 8 cm /Im Do Q
              q 32 0 0 32 92 8 cm /Im Do Q"
                .to_vec(),
        ));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => contents,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im" => image } },
            "MediaBox" => vec![0.into(), 0.into(), 128.into(), 100.into()],
        });
        doc.objects.insert(
            pages,
            LoObject::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut pdf = Vec::new();
        doc.save_to(&mut pdf).expect("write test PDF");
        let previews = pdf_bytes_to_png_pages(&pdf, 72, None, true).expect("finalized preview");
        let img = crate::image_native::load_from_memory(&previews[0])
            .expect("preview PNG")
            .into_rgba8();
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        let yellow = [255, 255, 0, 255];
        let white = [255; 4];
        // At 72 dpi, PNG (x, y) corresponds to PDF (x, 100 - y).
        for (x, y, color) in [
            (16, 16, green),
            (16, 32, red),
            (32, 16, yellow),
            (32, 32, blue),
            (72, 16, red),
            (56, 32, yellow),
            (96, 32, red),
            (112, 16, yellow),
            (30, 68, red),
            (46, 68, green),
            (18, 84, blue),
            (34, 84, yellow),
            (10, 68, white),
            (64, 68, white),
            (80, 68, yellow),
            (100, 68, red),
        ] {
            assert_eq!(img.get_pixel(x, y).0, color, "pixel ({x}, {y})");
        }
    }

    #[test]
    fn packed_image_and_mask_use_raw_indices_and_skip_row_padding() {
        let mut doc = LoDocument::with_version("1.7");
        let lookup = doc.add_object(LoStream::new(
            LoDictionary::new(),
            vec![200, 0, 0, 0, 100, 0, 0, 0, 50],
        ));
        let mask = doc.add_object(LoStream::new(
            dictionary! {
                "Width" => 3, "Height" => 2,
                "BitsPerComponent" => 4, "ColorSpace" => "DeviceGray",
            },
            vec![0x12, 0x3f, 0x45, 0x6f],
        ));
        let stream = LoStream::new(
            dictionary! {
                "Width" => 3, "Height" => 2, "BitsPerComponent" => 2,
                "ColorSpace" => vec![
                    LoObject::Name(b"Indexed".to_vec()),
                    LoObject::Name(b"DeviceRGB".to_vec()),
                    2.into(),
                    lookup.into(),
                ],
                "SMask" => mask,
            },
            vec![0x1b, 0x93], // 0 1 2 [pad] / 2 1 0 [pad]
        );
        let uri = image_stream_to_data_uri(&doc, &stream).expect("indexed PNG");
        let png = crate::base64::decode_standard(uri.split_once(',').unwrap().1).unwrap();
        let rgba = crate::image_native::load_from_memory(&png)
            .unwrap()
            .into_rgba8();
        assert_eq!(
            rgba.as_bytes(),
            &[
                200, 0, 0, 17, 0, 100, 0, 34, 0, 0, 50, 51, 0, 0, 50, 68, 0, 100, 0, 85, 200, 0, 0,
                102
            ]
        );
        assert!(raw_image_data_to_png_uri(&doc, &stream, &[0x1b]).is_none());
        assert!(raw_image_data_to_png_uri(&doc, &stream, &[0x1b, 0xf3]).is_none());
    }

    #[test]
    fn image_stream_to_data_uri_supports_indexed_cmyk_lookup_stream() {
        let mut doc = LoDocument::with_version("1.7");
        let lookup_id = doc.add_object(LoStream::new(
            LoDictionary::new(),
            vec![
                0, 0, 0, 0, // index 0 -> white (CMYK)
                0, 255, 255, 0, // index 1 -> red (CMYK)
            ],
        ));
        let image_stream = LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "BitsPerComponent" => 8,
                "ColorSpace" => vec![
                    LoObject::Name(b"Indexed".to_vec()),
                    LoObject::Name(b"DeviceCMYK".to_vec()),
                    1.into(),
                    lookup_id.into(),
                ],
            },
            vec![0u8, 1u8],
        );

        let uri = image_stream_to_data_uri(&doc, &image_stream).expect("indexed image to data uri");
        let b64 = uri.split_once(',').expect("data uri").1;
        let png = crate::base64::decode_standard(b64).expect("base64 decode");
        let img = crate::image_native::load_from_memory(&png)
            .expect("decode png")
            .into_rgba8();

        assert_eq!(img.width(), 2);
        assert_eq!(img.height(), 1);
        let left = img.get_pixel(0, 0).0;
        let right = img.get_pixel(1, 0).0;
        assert!(
            left[0] > 240 && left[1] > 240 && left[2] > 240,
            "expected white from indexed palette, got {:?}",
            left
        );
        assert!(
            right[0] > 200 && right[1] < 80 && right[2] < 80,
            "expected red from indexed palette, got {:?}",
            right
        );
    }

    #[test]
    fn image_stream_to_data_uri_supports_icc_based_gray_bpc1() {
        let mut doc = LoDocument::with_version("1.7");
        let icc_id = doc.add_object(LoStream::new(
            dictionary! {
                "N" => 1,
            },
            vec![0u8; 32],
        ));
        let image_stream = LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 8,
                "Height" => 1,
                "BitsPerComponent" => 1,
                "ColorSpace" => vec![
                    LoObject::Name(b"ICCBased".to_vec()),
                    icc_id.into(),
                ],
            },
            vec![0b1010_1010u8],
        );

        let uri = image_stream_to_data_uri(&doc, &image_stream).expect("icc image to data uri");
        let b64 = uri.split_once(',').expect("data uri").1;
        let png = crate::base64::decode_standard(b64).expect("base64 decode");
        let img = crate::image_native::load_from_memory(&png)
            .expect("decode png")
            .into_rgba8();

        assert_eq!(img.width(), 8);
        assert_eq!(img.height(), 1);
        let p0 = img.get_pixel(0, 0).0;
        let p1 = img.get_pixel(1, 0).0;
        assert!(
            p0[0] > 200 && p0[1] > 200 && p0[2] > 200,
            "expected white sample, got {:?}",
            p0
        );
        assert!(
            p1[0] < 80 && p1[1] < 80 && p1[2] < 80,
            "expected black sample, got {:?}",
            p1
        );
    }

    #[test]
    fn image_stream_to_data_uri_supports_separation_black_tint() {
        let doc = LoDocument::with_version("1.7");
        let tint_fn = LoObject::Dictionary(dictionary! {
            "FunctionType" => 2,
            "C0" => vec![0.into(), 0.into(), 0.into(), 0.into()],
            "C1" => vec![0.into(), 0.into(), 0.into(), 1.into()],
            "N" => 1,
        });
        let image_stream = LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "BitsPerComponent" => 8,
                "ColorSpace" => vec![
                    LoObject::Name(b"Separation".to_vec()),
                    LoObject::Name(b"Black".to_vec()),
                    LoObject::Name(b"DeviceCMYK".to_vec()),
                    tint_fn,
                ],
            },
            vec![0u8, 255u8],
        );

        let uri = image_stream_to_data_uri(&doc, &image_stream).expect("separation image to uri");
        let b64 = uri.split_once(',').expect("data uri").1;
        let png = crate::base64::decode_standard(b64).expect("base64 decode");
        let img = crate::image_native::load_from_memory(&png)
            .expect("decode png")
            .into_rgba8();

        assert_eq!(img.width(), 2);
        let left = img.get_pixel(0, 0).0;
        let right = img.get_pixel(1, 0).0;
        assert!(
            left[0] > 200 && left[1] > 200 && left[2] > 200,
            "expected white from tint=0, got {:?}",
            left
        );
        assert!(
            right[0] < 80 && right[1] < 80 && right[2] < 80,
            "expected black from tint=1, got {:?}",
            right
        );
    }

    #[test]
    fn image_stream_to_data_uri_supports_separation_sampled_tint() {
        let mut doc = LoDocument::with_version("1.7");
        let tint_fn_id = doc.add_object(LoStream::new(
            dictionary! {
                "FunctionType" => 0,
                "Domain" => vec![0.into(), 1.into()],
                "Range" => vec![0.into(), 1.into(), 0.into(), 1.into(), 0.into(), 1.into()],
                "Size" => vec![2.into()],
                "BitsPerSample" => 8,
                "Encode" => vec![0.into(), 1.into()],
                "Decode" => vec![0.into(), 1.into(), 0.into(), 1.into(), 0.into(), 1.into()],
            },
            vec![
                255, 255, 255, // sample 0 => white
                0, 0, 255, // sample 1 => blue
            ],
        ));
        let image_stream = LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "BitsPerComponent" => 8,
                "ColorSpace" => vec![
                    LoObject::Name(b"Separation".to_vec()),
                    LoObject::Name(b"SpotBlue".to_vec()),
                    LoObject::Name(b"DeviceRGB".to_vec()),
                    LoObject::Reference(tint_fn_id),
                ],
            },
            vec![0u8, 255u8],
        );

        let uri = image_stream_to_data_uri(&doc, &image_stream).expect("separation image to uri");
        let b64 = uri.split_once(',').expect("data uri").1;
        let png = crate::base64::decode_standard(b64).expect("base64 decode");
        let img = crate::image_native::load_from_memory(&png)
            .expect("decode png")
            .into_rgba8();

        let left = img.get_pixel(0, 0).0;
        let right = img.get_pixel(1, 0).0;
        assert!(
            left[0] > 200 && left[1] > 200 && left[2] > 200,
            "expected white from tint=0, got {:?}",
            left
        );
        assert!(
            right[0] < 80 && right[1] < 80 && right[2] > 200,
            "expected blue from tint=1, got {:?}",
            right
        );
    }

    #[test]
    fn image_stream_to_data_uri_applies_soft_mask_alpha() {
        let mut doc = LoDocument::with_version("1.7");
        let smask_id = doc.add_object(LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "BitsPerComponent" => 8,
                "ColorSpace" => LoObject::Name(b"DeviceGray".to_vec()),
            },
            vec![0u8, 255u8],
        ));
        let image_stream = LoStream::new(
            dictionary! {
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "BitsPerComponent" => 8,
                "ColorSpace" => LoObject::Name(b"DeviceRGB".to_vec()),
                "SMask" => LoObject::Reference(smask_id),
            },
            vec![255, 0, 0, 255, 0, 0],
        );

        let uri = image_stream_to_data_uri(&doc, &image_stream).expect("image to uri");
        let b64 = uri.split_once(',').expect("data uri").1;
        let png = crate::base64::decode_standard(b64).expect("base64 decode");
        let img = crate::image_native::load_from_memory(&png)
            .expect("decode png")
            .into_rgba8();

        let p0 = img.get_pixel(0, 0).0;
        let p1 = img.get_pixel(1, 0).0;
        assert!(
            p0[3] < 20,
            "expected near-transparent alpha from SMask, got {:?}",
            p0
        );
        assert!(
            p1[3] > 230,
            "expected opaque alpha from SMask, got {:?}",
            p1
        );
    }

    #[test]
    fn color_from_components_in_space_supports_indexed_and_separation() {
        let indexed = RasterColorSpace::Indexed {
            base: RasterDirectColor::Rgb,
            lookup: vec![
                255, 255, 255, // 0 -> white
                0, 0, 200, // 1 -> blue
            ],
        };
        let indexed_color =
            color_from_components_in_space(&[1.0], Some(&indexed)).expect("indexed color");
        assert!(
            indexed_color.r < 0.2 && indexed_color.g < 0.2 && indexed_color.b > 0.7,
            "expected blue indexed color, got {:?}",
            indexed_color
        );

        let separation = RasterColorSpace::Separation {
            lookup_rgb: vec![(255, 255, 255), (20, 20, 20)],
        };
        let sep_color =
            color_from_components_in_space(&[1.0], Some(&separation)).expect("separation color");
        assert!(
            sep_color.r < 0.2 && sep_color.g < 0.2 && sep_color.b < 0.2,
            "expected dark separation color, got {:?}",
            sep_color
        );
    }

    #[test]
    fn strip_inline_images_removes_inline_image_block() {
        let bytes = b"q\nBI\n/W 1 /H 1 /BPC 1 /CS /DeviceGray\nID\n\x80\nEI\nQ\n";
        let stripped = strip_inline_images(bytes).expect("strip");
        let text = String::from_utf8_lossy(&stripped);
        assert!(
            !text.contains("BI"),
            "expected inline image block to be removed"
        );
        let decoded = Content::decode(&stripped).expect("decode stripped content");
        assert!(
            decoded.operations.len() >= 2,
            "expected at least q/Q operations, got {}",
            decoded.operations.len()
        );
    }

    #[test]
    fn decode_with_to_unicode_handles_utf16be_codes() {
        let mut cmap = PdfToUnicodeMap::default();
        cmap.insert(2, 0x0026, "C".to_string());
        cmap.insert(2, 0x004B, "h".to_string());
        cmap.insert(2, 0x0048, "e".to_string());
        cmap.insert(2, 0x0046, "c".to_string());
        cmap.insert(2, 0x004E, "k".to_string());
        cmap.insert(2, 0x0003, " ".to_string());
        let bytes = vec![
            0x00, 0x26, 0x00, 0x4B, 0x00, 0x48, 0x00, 0x46, 0x00, 0x4E, 0x00, 0x03,
        ];
        let decoded = decode_with_to_unicode(&bytes, &cmap).expect("decode");
        assert_eq!(decoded, "Check ");
    }

    #[test]
    fn decode_with_to_unicode_handles_single_byte_codes() {
        let mut cmap = PdfToUnicodeMap::default();
        cmap.insert(1, 0x48, "H".to_string());
        cmap.insert(1, 0x69, "i".to_string());
        let decoded = decode_with_to_unicode(b"Hi", &cmap).expect("decode");
        assert_eq!(decoded, "Hi");
    }

    #[test]
    fn decode_text_operand_uses_winansi_single_byte_mapping() {
        let mut font = PdfFontResource::default();
        font.metrics.code_encoding = PdfCharCodeWidthEncoding::SingleByte;
        font.metrics.single_byte_text_encoding = PdfSingleByteTextEncoding::WinAnsi;
        let obj = LoObject::String(
            vec![b'E', b'm', b'p', b'l', b'o', b'y', b'e', b'e', 0x92, b's'],
            crate::pdf_native::StringFormat::Literal,
        );
        let decoded = decode_text_operand(Some(&obj), Some(&font)).expect("decode");
        assert_eq!(decoded, "Employee\u{2019}s");
    }

    #[test]
    fn standardized_single_byte_font_encodings_decode_canonical_bytes() {
        let cases = [
            (PdfSingleByteTextEncoding::Standard, b'A', "A"),
            (PdfSingleByteTextEncoding::MacRoman, 0x80, "\u{00c4}"),
            (PdfSingleByteTextEncoding::MacExpert, 0x21, "\u{f721}"),
            (PdfSingleByteTextEncoding::WinAnsi, 0x80, "\u{20ac}"),
            (PdfSingleByteTextEncoding::PdfDoc, 0x80, "\u{2022}"),
        ];

        for (encoding, byte, expected) in cases {
            let metrics = PdfFontMetrics {
                single_byte_text_encoding: encoding,
                ..PdfFontMetrics::default()
            };
            assert_eq!(decode_single_byte_text(&[byte], &metrics), expected);
        }

        assert_eq!(
            PdfSingleByteTextEncoding::default(),
            PdfSingleByteTextEncoding::Standard
        );
        assert_eq!(
            decode_single_byte_text(&[0], &PdfFontMetrics::default()),
            ""
        );
    }

    #[test]
    fn simple_font_encoding_names_and_base_encoding_are_recognized() {
        let doc = LoDocument::with_version("1.7");
        let direct_cases: &[(&[u8], PdfSingleByteTextEncoding)] = &[
            (b"StandardEncoding", PdfSingleByteTextEncoding::Standard),
            (b"MacRomanEncoding", PdfSingleByteTextEncoding::MacRoman),
            (b"MacExpertEncoding", PdfSingleByteTextEncoding::MacExpert),
            (b"WinAnsiEncoding", PdfSingleByteTextEncoding::WinAnsi),
            (b"PDFDocEncoding", PdfSingleByteTextEncoding::PdfDoc),
        ];

        for (name, expected) in direct_cases {
            let font_dict = dictionary! {
                "Encoding" => LoObject::Name(name.to_vec()),
            };
            assert_eq!(parse_simple_font_text_encoding(&doc, &font_dict), *expected);
        }

        let font_dict = dictionary! {
            "Encoding" => LoObject::Dictionary(dictionary! {
                "BaseEncoding" => LoObject::Name(b"MacRomanEncoding".to_vec()),
            }),
        };
        assert_eq!(
            parse_simple_font_text_encoding(&doc, &font_dict),
            PdfSingleByteTextEncoding::MacRoman
        );
        assert_eq!(
            parse_simple_font_text_encoding(&doc, &LoDictionary::new()),
            PdfSingleByteTextEncoding::Standard
        );
    }

    #[test]
    fn decode_text_operand_applies_single_byte_difference_map() {
        let mut font = PdfFontResource::default();
        font.metrics.code_encoding = PdfCharCodeWidthEncoding::SingleByte;
        font.metrics.single_byte_text_encoding = PdfSingleByteTextEncoding::WinAnsi;
        font.metrics
            .single_byte_code_map
            .insert(0x14, "M".to_string());
        font.metrics
            .single_byte_code_map
            .insert(0x15, "N".to_string());
        let obj = LoObject::String(
            vec![0x14, 0x15, b' '],
            crate::pdf_native::StringFormat::Literal,
        );
        let decoded = decode_text_operand(Some(&obj), Some(&font)).expect("decode");
        assert_eq!(decoded, "MN ");
    }

    #[test]
    fn glyph_name_to_unicode_handles_small_caps_and_ligatures() {
        assert_eq!(glyph_name_to_unicode(b"m.sc").as_deref(), Some("M"));
        assert_eq!(glyph_name_to_unicode(b"fi").as_deref(), Some("fi"));
        assert_eq!(glyph_name_to_unicode(b"uni00A0").as_deref(), Some(" "));
        assert_eq!(glyph_name_to_unicode(b"period").as_deref(), Some("."));
    }

    #[test]
    fn parse_to_unicode_cmap_supports_single_byte_source_codes() {
        let mut doc = LoDocument::with_version("1.7");
        let cmap = br#"/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
1 begincodespacerange
<00> <FF>
endcodespacerange
3 beginbfchar
<01> <0046>
<02> <0041>
<03> <0043>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end
end
"#;
        let tu_id = doc.add_object(LoStream::new(dictionary! {}, cmap.to_vec()));
        let font_dict = dictionary! {
            "ToUnicode" => LoObject::Reference(tu_id),
        };
        let parsed = parse_to_unicode_cmap(&doc, &font_dict);
        assert_eq!(parsed.get(1, 0x01).as_deref(), Some("F"));
        assert_eq!(parsed.get(1, 0x02).as_deref(), Some("A"));
        assert_eq!(parsed.get(1, 0x03).as_deref(), Some("C"));
    }

    #[test]
    fn parse_to_unicode_cmap_supports_multiline_ranges_and_four_byte_codes() {
        let mut doc = LoDocument::with_version("1.7");
        let cmap = br#"1 beginbfchar
<01020304> <D83DDE00>
endbfchar
2 beginbfrange
<0001> <0003> <0041>
<10> <12> [
  <0061>
  <0062>
  <0063>
]
endbfrange
"#;
        let to_unicode_id = doc.add_object(LoStream::new(dictionary! {}, cmap.to_vec()));
        let font_dict = dictionary! {
            "ToUnicode" => LoObject::Reference(to_unicode_id),
        };
        let parsed = parse_to_unicode_cmap(&doc, &font_dict);
        assert_eq!(parsed.get(4, 0x0102_0304).as_deref(), Some("😀"));
        assert_eq!(parsed.get(2, 0x0001).as_deref(), Some("A"));
        assert_eq!(parsed.get(2, 0x0003).as_deref(), Some("C"));
        assert_eq!(parsed.get(1, 0x10).as_deref(), Some("a"));
        assert_eq!(parsed.get(1, 0x12).as_deref(), Some("c"));
        assert_eq!(
            decode_with_to_unicode(&[1, 2, 3, 4], &parsed).as_deref(),
            Some("😀")
        );
    }

    #[test]
    fn cid_cmap_remaps_widths_and_rejects_out_of_range_values() {
        let mut doc = LoDocument::with_version("1.7");
        let cmap = br#"2 begincidchar
<0048> 3
<0049> 1
endcidchar
3 begincidrange
<0050> <0052> 7
<0060> <005F> 2
<0070> <0072> 65535
endcidrange"#;
        let encoding = doc.add_object(LoStream::new(dictionary! {}, cmap.to_vec()));
        let descendant = doc.add_object(dictionary! {
            "Subtype" => "CIDFontType0",
            "DW" => 1000,
            "W" => vec![1.into(), vec![500.into()].into(), 3.into(), vec![800.into()].into()],
        });
        let dict = dictionary! {
            "Subtype" => "Type0",
            "Encoding" => LoObject::Reference(encoding),
            "DescendantFonts" => vec![LoObject::Reference(descendant)],
        };
        let map = parse_cid_encoding_map(&doc, &dict).expect("valid CID CMap");
        assert_eq!(map.len(), 5);
        assert_eq!(map.get(&0x48), Some(&3));
        assert_eq!(map.get(&0x49), Some(&1));
        assert_eq!(map.get(&0x52), Some(&9));
        let metrics = parse_type0_font_metrics(&doc, &dict, &PdfToUnicodeMap::default());
        assert_eq!(metrics.widths.get(&0x48), Some(&800.0));
        assert_eq!(metrics.widths.get(&0x49), Some(&500.0));
        assert_eq!(metrics.widths.get(&0x50), Some(&1000.0));
    }

    #[test]
    fn advance_from_pdf_codes_uses_type0_widths_without_double_scaling() {
        let mut state = ParseState::default();
        state.font_size = Pt::from_f32(1.0);
        state.text_matrix = Matrix::from_operands(7.0, 0.0, 0.0, 7.0, 0.0, 0.0);
        state.text_h_scale = 1.0;

        let mut font = PdfFontResource::default();
        font.metrics.default_width = 1000.0;
        font.metrics.code_encoding = PdfCharCodeWidthEncoding::TwoByteBigEndian;
        font.metrics.widths.insert(0x0041, 600.0); // 'A'
        font.metrics.widths.insert(0x0003, 250.0); // mapped space
        font.to_unicode.insert(2, 0x0003, " ".to_string());

        let bytes = [0x00, 0x41, 0x00, 0x03, 0x00, 0x41];
        let tx = advance_from_pdf_codes(&bytes, &state, &font).expect("advance");
        assert!(
            (tx - 1.45).abs() < 0.001,
            "expected text-space advance 1.45, got {tx}"
        );

        let mut moved = state.clone();
        advance_text_matrix(&mut moved, tx);
        assert!(
            (moved.text_matrix.e - 10.15).abs() < 0.02,
            "expected user-space x move 10.15 from matrix scale, got {}",
            moved.text_matrix.e
        );
    }

    #[test]
    fn glyph_id_for_code_supports_identity_and_table_maps() {
        let mut font = PdfFontResource::default();
        font.code_to_gid = PdfCodeToGlyphMap::Identity;
        assert_eq!(glyph_id_for_code(&font, 123), Some(123));

        font.code_to_gid = PdfCodeToGlyphMap::Table(vec![0, 7, 42]);
        assert_eq!(glyph_id_for_code(&font, 1), Some(7));
        assert_eq!(glyph_id_for_code(&font, 2), Some(42));
        // Out-of-range falls back to identity code.
        assert_eq!(glyph_id_for_code(&font, 9), Some(9));
    }

    #[test]
    fn emit_glyph_run_emits_draw_command_for_type0_codes() {
        let mut commands = Vec::new();
        let mut state = ParseState::default();
        state.font_size = Pt::from_f32(12.0);
        state.text_matrix = Matrix::from_operands(1.0, 0.0, 0.0, -1.0, 72.0, 720.0);
        state.text_h_scale = 1.0;

        let mut font = PdfFontResource::default();
        font.embedded_font = Some(Arc::new(vec![1u8]));
        font.code_to_gid = PdfCodeToGlyphMap::Identity;
        font.metrics.default_width = 1000.0;
        font.metrics.widths.insert(65, 600.0); // 'A'

        let emitted = emit_glyph_run(&mut commands, &state, 792.0, &[65], Some(&font));
        assert!(emitted);
        assert_eq!(commands.len(), 1);
        match &commands[0] {
            Command::DrawGlyphRun {
                glyph_ids,
                advances,
                m00,
                m01,
                m10,
                m11,
                ..
            } => {
                assert_eq!(glyph_ids, &vec![65]);
                assert_eq!(advances.len(), 1);
                assert!(advances[0].0.to_f32() > 7.0 && advances[0].0.to_f32() < 7.5);
                assert!(advances[0].1.to_f32().abs() < 0.001);
                assert!((*m00 - 1.0).abs() < 0.001);
                assert!((*m01).abs() < 0.001);
                assert!((*m10).abs() < 0.001);
                assert!((*m11 + 1.0).abs() < 0.001);
            }
            other => panic!("expected DrawGlyphRun, got {:?}", other),
        }
    }

    #[test]
    fn emit_glyph_run_rotated_matrix_produces_vertical_advances() {
        let mut commands = Vec::new();
        let mut state = ParseState::default();
        state.font_size = Pt::from_f32(1.0);
        state.text_matrix = Matrix::from_operands(0.0, 8.0, -8.0, 0.0, 42.712, 545.371);
        state.text_h_scale = 1.0;

        let mut font = PdfFontResource::default();
        font.embedded_font = Some(Arc::new(vec![1u8]));
        font.code_to_gid = PdfCodeToGlyphMap::Identity;
        font.metrics.default_width = 1000.0;
        font.metrics.widths.insert(65, 600.0);

        let emitted = emit_glyph_run(&mut commands, &state, 792.0, &[65, 65], Some(&font));
        assert!(emitted);
        match &commands[0] {
            Command::DrawGlyphRun {
                advances, m00, m01, ..
            } => {
                assert_eq!(advances.len(), 2);
                assert!(advances[0].1.to_f32().abs() > 1.0);
                assert!(advances[0].0.to_f32().abs() < 0.1);
                assert!((*m00).abs() < 0.001);
                assert!((*m01 - 8.0).abs() < 0.001);
            }
            _ => panic!("expected DrawGlyphRun"),
        }
    }

    #[test]
    fn decode_operand_codes_uses_two_byte_encoding() {
        let obj = LoObject::String(
            vec![0x00, 0x41, 0x00, 0x42],
            crate::pdf_native::StringFormat::Literal,
        );
        let mut font = PdfFontResource::default();
        font.metrics.code_encoding = PdfCharCodeWidthEncoding::TwoByteBigEndian;
        let codes = decode_operand_codes(Some(&obj), Some(&font)).expect("codes");
        assert_eq!(codes, vec![0x0041, 0x0042]);
    }

    #[test]
    fn pdf_raster_skips_invisible_text_render_mode() {
        let temp_dir = std::env::temp_dir().join(format!(
            "fullbleed_pdf_raster_tr3_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("mkdir");
        let pdf_path = temp_dir.join("tr3.pdf");

        let mut doc = LoDocument::with_version("1.7");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content = b"BT\n/F1 36 Tf\n3 Tr\n72 720 Td\n(HIDDEN TEXT) Tj\nET\n".to_vec();
        let content_id = doc.add_object(LoStream::new(LoDictionary::new(), content));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        let pages = dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        };
        doc.objects.insert(pages_id, LoObject::Dictionary(pages));
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.compress();
        doc.save(&pdf_path).expect("save");

        let pages = pdf_path_to_png_pages(&pdf_path, 120, None, true).expect("raster");
        assert_eq!(pages.len(), 1);
        let img = crate::image_native::load_from_memory(&pages[0])
            .expect("png")
            .into_rgba8();
        assert!(
            !has_non_white_pixel(&img),
            "expected no visible text for Tr=3 mode"
        );
    }

    #[test]
    fn fullbleed_type3_metadata_recovers_source_font_and_glyph_ids() {
        assert_eq!(
            parse_fullbleed_type3_font_name("Lato-Regular-T3-09-B31259"),
            Some(("Lato-Regular".to_string(), 31_259))
        );
        assert_eq!(parse_fullbleed_type3_font_name("Ordinary-Type3-Font"), None);

        let doc = LoDocument::with_version("1.7");
        let font_dict = dictionary! {
            "Subtype" => "Type3",
            "Encoding" => dictionary! {
                "Differences" => vec![
                    LoObject::Integer(34),
                    LoObject::Name(b"g0022".to_vec()),
                    LoObject::Integer(158),
                    LoObject::Name(b"g099E".to_vec()),
                ],
            },
        };
        let map = parse_code_to_gid_map(&doc, &font_dict, PdfCharCodeWidthEncoding::SingleByte);
        match map {
            PdfCodeToGlyphMap::Table(values) => {
                assert_eq!(values[34], 0x0022);
                assert_eq!(values[158], 0x099E);
            }
            _ => panic!("expected generated Type 3 glyph table"),
        }
    }

    fn synthetic_bold_pdf(html: &str) -> Vec<u8> {
        let mut bundle = crate::AssetBundle::default();
        bundle.add(crate::Asset::new(
            "PreviewRegular".to_string(),
            crate::AssetKind::Font,
            include_bytes!("../python/fullbleed_assets/fonts/NotoSans-Regular.ttf").to_vec(),
            None,
            true,
        ));
        let engine = crate::FullBleed::builder()
            .register_bundle(bundle)
            .build()
            .expect("engine");
        engine
            .render_to_buffer(
                html,
                "@page { size: 240pt 100pt; margin: 12pt; } body { margin: 0; font-family: PreviewRegular; font-size: 24pt; font-weight: 700; }",
            )
            .expect("synthetic-bold PDF")
    }

    #[test]
    fn finalized_preview_paints_generated_synthetic_bold_text() {
        let pdf = synthetic_bold_pdf("<p>Synthetic Bold 2048</p>");
        let doc = LoDocument::load_mem(&pdf).expect("parse PDF");
        let (pages, fonts) = parse_pdf_pages(&doc).expect("lower PDF for preview");
        assert!(!fonts.is_empty());
        assert!(
            pages[0].commands.iter().any(|cmd| matches!(
                cmd,
                Command::DrawSyntheticBoldGlyphRun { glyph_ids, stroke_width, .. }
                    if *stroke_width > Pt::ZERO && !glyph_ids.is_empty() && !glyph_ids.contains(&0)
            )),
            "bold-only text needs its source subset and synthetic stroke on replay"
        );
    }

    #[test]
    fn finalized_preview_paints_generated_synthetic_bold_forms() {
        // An accented run keeps the paint forms and the Unicode search layer.
        let pdf = synthetic_bold_pdf("<p>Café 2048</p>");
        assert!(
            pdf.windows(b"/Subtype /Form".len())
                .any(|window| window == b"/Subtype /Form"),
            "fixture must exercise the reusable glyph paint path"
        );

        let doc = LoDocument::load_mem(&pdf).expect("parse PDF");
        let (pages, embedded_fonts) = parse_pdf_pages(&doc).expect("lower PDF for preview");
        assert!(!embedded_fonts.is_empty());
        assert!(
            pages[0].commands.iter().any(
                |command| matches!(command, Command::DefineForm { commands, .. }
                    if commands.iter().any(|command| matches!(command, Command::FillStroke)))
            ),
            "preview must lower the visible glyph forms to painted paths"
        );

        let previews = pdf_bytes_to_png_pages(&pdf, 120, None, true).expect("finalized preview");
        assert_eq!(previews.len(), 1);
        let image = crate::image_native::load_from_memory(&previews[0])
            .expect("preview PNG")
            .into_rgba8();
        assert!(has_non_white_pixel(&image));
    }

    #[test]
    fn finalized_preview_keeps_template_and_overlay_font_subsets_distinct() {
        let root = std::env::temp_dir().join(format!(
            "fullbleed_preview_font_subsets_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("fixture directory");
        let mut bundle = crate::AssetBundle::default();
        bundle.add(crate::Asset::new(
            "PreviewFace".to_string(),
            crate::AssetKind::Font,
            include_bytes!("../python/fullbleed_assets/fonts/NotoSans-Regular.ttf").to_vec(),
            None,
            true,
        ));
        let engine = crate::FullBleed::builder()
            .register_bundle(bundle)
            .build()
            .expect("engine");
        let css = "@page { size: 300pt 140pt; margin: 0; } body { margin: 0; font: 22pt PreviewFace; } p { position: absolute; left: 12pt; margin: 0; } .top { top: 12pt; } .bottom { top: 76pt; }";
        for (index, (first, second)) in
            [("ABCD", "WXYZ 0123456789 -"), ("WXYZ 0123456789 -", "ABCD")]
                .into_iter()
                .enumerate()
        {
            let template_html = format!("<p class='top'>{first}</p>");
            let overlay_html = format!("<p class='bottom'>{second}</p>");
            let template = engine
                .render_to_buffer(&template_html, css)
                .expect("template");
            let overlay = engine
                .render_to_buffer(&overlay_html, css)
                .expect("overlay");
            let (_, template_fonts) =
                parse_pdf_pages(&LoDocument::load_mem(&template).expect("template PDF"))
                    .expect("template font programs");
            let (_, overlay_fonts) =
                parse_pdf_pages(&LoDocument::load_mem(&overlay).expect("overlay PDF"))
                    .expect("overlay font programs");
            assert_eq!(template_fonts.len(), 1);
            assert_eq!(overlay_fonts.len(), 1);
            assert!(
                template_fonts.values().next() != overlay_fonts.values().next(),
                "the fixture must contain different subsets of the same face"
            );
            let control = engine
                .render_to_buffer(&format!("{template_html}{overlay_html}"), css)
                .expect("combined control");
            let template_path = root.join(format!("template-{index}.pdf"));
            let overlay_path = root.join(format!("overlay-{index}.pdf"));
            let output_path = root.join(format!("composed-{index}.pdf"));
            std::fs::write(&template_path, &template).expect("write template");
            std::fs::write(&overlay_path, &overlay).expect("write overlay");
            std::fs::write(root.join(format!("control-{index}.pdf")), &control)
                .expect("write control");
            let mut catalog = TemplateCatalog::default();
            catalog
                .insert(TemplateAsset {
                    template_id: "background".to_string(),
                    pdf_path: template_path,
                    sha256: None,
                    page_count: Some(1),
                })
                .expect("catalog");
            let plan = [ComposePagePlan {
                template_id: "background".to_string(),
                template_page_index: 0,
                overlay_page_index: 0,
                dx: 0.0,
                dy: 0.0,
            }];
            compose_overlay_with_template_catalog(&catalog, &overlay_path, &output_path, &plan)
                .expect("compose");
            let actual =
                pdf_path_to_png_pages(&output_path, 96, None, true).expect("composed preview");
            let expected =
                pdf_bytes_to_png_pages(&control, 96, None, true).expect("control preview");
            assert_eq!(actual.len(), 1);
            assert_eq!(expected.len(), 1);
            std::fs::write(root.join(format!("actual-{index}.png")), &actual[0])
                .expect("actual PNG");
            std::fs::write(root.join(format!("expected-{index}.png")), &expected[0])
                .expect("expected PNG");
            assert!(
                actual[0] == expected[0],
                "composition must preserve both subsets; retained fixture: {}",
                root.display()
            );
        }
    }

    #[test]
    fn base14_preview_uses_standard_helvetica_advances_without_widths() {
        let doc = LoDocument::with_version("1.7");
        let font = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                "Encoding" => "WinAnsiEncoding",
            }),
        )
        .expect("standard font");
        let mut state = ParseState::default();
        state.font_size = Pt::from_f32(12.0);
        // Adobe Helvetica widths are i=222, W=944, and space=278 per 1000 em.
        for (code, advance) in [(b'i', 2.664), (b'W', 11.328), (b' ', 3.336)] {
            assert!(
                (glyph_advance_text_space(u16::from(code), &state, &font) - advance).abs() < 0.0001
            );
        }
        assert!((advance_from_pdf_codes(b"iWi", &state, &font).unwrap() - 16.656).abs() < 0.0001);
    }

    #[test]
    fn base14_preview_recognizes_all_standard_fonts_and_builtin_symbols() {
        let doc = LoDocument::with_version("1.7");
        for (name, space) in [
            ("Courier", 600.0),
            ("Courier-Bold", 600.0),
            ("Courier-Oblique", 600.0),
            ("Courier-BoldOblique", 600.0),
            ("Helvetica", 278.0),
            ("Helvetica-Bold", 278.0),
            ("Helvetica-Oblique", 278.0),
            ("Helvetica-BoldOblique", 278.0),
            ("Times-Roman", 250.0),
            ("Times-Bold", 250.0),
            ("Times-Italic", 250.0),
            ("Times-BoldItalic", 250.0),
            ("Symbol", 250.0),
            ("ZapfDingbats", 278.0),
        ] {
            let font = resolve_font_resource(
                &doc,
                &LoObject::Dictionary(dictionary! {
                    "Type" => "Font", "Subtype" => "Type1",
                    "BaseFont" => LoObject::Name(name.as_bytes().to_vec()),
                }),
            )
            .unwrap();
            assert!(font.metrics.standard14, "{name}");
            assert_eq!(font.metrics.widths.get(&32), Some(&space), "{name}");
            match name {
                "Symbol" => {
                    assert_eq!(decode_single_code(65, &font), "\u{0391}");
                    assert_eq!(font.metrics.widths.get(&65), Some(&722.0));
                }
                "ZapfDingbats" => {
                    assert_eq!(decode_single_code(33, &font), "\u{2701}");
                    assert_eq!(font.metrics.widths.get(&33), Some(&974.0));
                }
                _ => assert_eq!(decode_single_code(65, &font), "A"),
            }
        }
    }

    #[test]
    fn base14_preview_applies_base_encodings_and_differences() {
        let doc = LoDocument::with_version("1.7");
        for (encoding, code, text, width) in [
            ("StandardEncoding", 39, "\u{2019}", 222.0),
            ("WinAnsiEncoding", 39, "'", 191.0),
            ("WinAnsiEncoding", 128, "\u{20ac}", 556.0),
            ("MacRomanEncoding", 128, "\u{00c4}", 667.0),
        ] {
            let font = resolve_font_resource(
                &doc,
                &LoObject::Dictionary(dictionary! {
                    "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                    "Encoding" => LoObject::Name(encoding.as_bytes().to_vec()),
                }),
            )
            .unwrap();
            assert_eq!(decode_single_code(code, &font), text, "{encoding}");
            assert_eq!(font.metrics.widths.get(&code), Some(&width), "{encoding}");
        }
        let font = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                "Encoding" => LoObject::Dictionary(dictionary! {
                    "BaseEncoding" => "WinAnsiEncoding",
                    "Differences" => LoObject::Array(vec![65.into(), LoObject::Name(b"W".to_vec()),
                        LoObject::Name(b"i".to_vec()), LoObject::Name(b"fi".to_vec()),
                        LoObject::Name(b"not_a_real_glyph".to_vec())]),
                }),
            }),
        )
        .unwrap();
        for (code, text, width) in [(65, "W", 944.0), (66, "i", 222.0), (67, "\u{fb01}", 500.0)] {
            assert_eq!(decode_single_code(code, &font), text);
            assert_eq!(font.metrics.widths.get(&code), Some(&width));
        }
        assert_eq!(decode_single_code(68, &font), "");
        assert!(!font.metrics.widths.contains_key(&68));
    }

    #[test]
    fn base14_preview_preserves_explicit_widths_embedded_fonts_and_unknown_fonts() {
        let mut doc = LoDocument::with_version("1.7");
        let font = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                "FirstChar" => 105, "LastChar" => 106,
                "Widths" => LoObject::Array(vec![900.into(), 20.into()]),
                "FontDescriptor" => LoObject::Dictionary(dictionary! { "MissingWidth" => 123 }),
            }),
        )
        .unwrap();
        assert_eq!(font.metrics.widths.len(), 2);
        assert_eq!(font.metrics.widths.get(&105), Some(&900.0));
        assert_eq!(font.metrics.widths.get(&106), Some(&20.0));
        assert_eq!(font.metrics.default_width, 123.0);
        assert!(!font.metrics.widths.contains_key(&u16::from(b'W')));

        let program = doc.add_object(LoStream::new(dictionary! {}, vec![0u8]));
        let embedded = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                "FontDescriptor" => LoObject::Dictionary(dictionary! { "FontFile2" => program }),
            }),
        )
        .unwrap();
        assert!(!embedded.metrics.standard14);
        assert!(embedded.metrics.widths.is_empty());
        let unknown = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "CustomFont",
            }),
        )
        .unwrap();
        assert!(!unknown.metrics.standard14);
        assert!(unknown.metrics.widths.is_empty());
        assert_eq!(unknown.metrics.default_width, 500.0);
    }

    #[test]
    fn base14_preview_positions_text_with_spacing_and_horizontal_scale() {
        let doc = LoDocument::with_version("1.7");
        let font = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            }),
        )
        .unwrap();
        let mut state = ParseState::default();
        state.font_size = Pt::from_f32(12.0);
        state.text_matrix = Matrix::translation(20.0, 30.0);
        state.char_spacing = 2.0;
        state.word_spacing = 3.0;
        state.text_h_scale = 0.5;
        let codes: Vec<_> = b"iW i".iter().copied().map(u16::from).collect();
        let mut commands = Vec::new();
        assert!(emit_text_by_codes(
            &mut commands,
            &state,
            100.0,
            &codes,
            &font
        ));
        let positions: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                Command::DrawString { x, .. } => Some(x.to_f32()),
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 4);
        for (actual, expected) in positions.iter().zip([20.0, 22.332, 28.996, 33.164]) {
            assert!(
                (actual - expected).abs() < 0.002,
                "{actual} versus {expected}"
            );
        }
    }

    #[test]
    fn base14_preview_keeps_visible_glyph_separate_from_to_unicode_text() {
        let doc = LoDocument::with_version("1.7");
        let mut font = resolve_font_resource(
            &doc,
            &LoObject::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            }),
        )
        .unwrap();
        font.to_unicode.insert(1, u32::from(b'W'), "i".to_string());
        assert_eq!(decode_single_code(u16::from(b'W'), &font), "W");
        assert_eq!(
            decode_text_operand(
                Some(&LoObject::String(
                    b"W".to_vec(),
                    crate::pdf_native::StringFormat::Literal
                )),
                Some(&font)
            )
            .as_deref(),
            Some("i")
        );
        assert_eq!(font.metrics.widths.get(&u16::from(b'W')), Some(&944.0));
    }

    #[test]
    fn normalize_pdf_font_name_strips_subset_prefix() {
        assert_eq!(
            normalize_pdf_font_name("ABCDEF+Helvetica-Bold"),
            "Helvetica-Bold"
        );
        assert_eq!(
            normalize_pdf_font_name("/XYZQWE+Inter-Italic"),
            "Inter-Italic"
        );
        assert_eq!(normalize_pdf_font_name("Helvetica"), "Helvetica");
    }
}
