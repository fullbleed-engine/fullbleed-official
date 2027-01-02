mod color;
mod indic;
mod outlines;

use crate::canvas::{
    Command, Document, ImageSourceClip, META_HTML_FIGURE_GROUP_KEY, META_LIST_NUMBERING_KEY, Page,
    PageGeometry, ResolvedImageSourceCrop,
};
use crate::debug::json_escape;
use crate::font::{
    FontProgramKind, FontRegistry, GlyphOutlineCommand, RegisteredFont, RegisteredGlyphOutline,
};
use crate::metrics::{DocumentMetrics, PageMetrics};
use crate::pdf_identity::{IdentityWriter, PdfIdentity, PdfTimestamp};
use crate::pdf_links::{DocumentLinks, Link, Target};
use crate::perf::{PerfLogger, Timer};
use crate::sfnt::{Face as SfntFace, GlyphId};
use crate::types::{
    Color, ColorSpace, MixBlendMode, PageOrientation, Pt, Shading, ShadingStop, Size,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Debug, Clone)]
pub(crate) struct PdfOptions {
    // When true, identical image bytes (even if referenced via different paths/data URIs)
    // are embedded once and reused via a single XObject resource.
    pub reuse_xobjects: bool,
    pub trusted_jpeg_passthrough: bool,
    pub reuse_png_streams: bool,
    // When false, force WinAnsi fonts (no CID/Unicode) for maximum speed.
    pub unicode_support: bool,
    // When false, skip shaping; use direct codepoint->gid mapping for Identity-H fonts.
    pub shape_text: bool,
    pub pdf_version: PdfVersion,
    pub pdf_profile: PdfProfile,
    pub output_intent: Option<OutputIntent>,
    pub document_lang: Option<String>,
    pub document_title: Option<String>,
    pub document_timestamp: Option<PdfTimestamp>,
    pub pdf_vt_job: Option<crate::PdfVtJob>,
    pub color_space: ColorSpace,
    // When true, page, form and glyph command streams are Flate-compressed.
    pub compress_content_streams: bool,
    // Keep tiny streams uncompressed to avoid compression overhead.
    pub compress_content_stream_min_bytes: usize,
    // Search depth used by compiled-flow page stream compression. This is a
    // per-render option so throughput and compact jobs can coexist safely in
    // one long-lived process.
    pub compiled_flow_compression: CompiledFlowCompression,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            reuse_xobjects: true,
            trusted_jpeg_passthrough: false,
            reuse_png_streams: false,
            unicode_support: true,
            shape_text: true,
            pdf_version: PdfVersion::Pdf17,
            pdf_profile: PdfProfile::None,
            output_intent: None,
            document_lang: None,
            document_title: None,
            document_timestamp: None,
            pdf_vt_job: None,
            color_space: ColorSpace::Rgb,
            compress_content_streams: true,
            compress_content_stream_min_bytes: 128,
            compiled_flow_compression: CompiledFlowCompression::Throughput,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompiledFlowCompression {
    #[default]
    Throughput,
    Compact,
}

impl CompiledFlowCompression {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Throughput => "throughput",
            Self::Compact => "compact",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfVersion {
    Pdf16,
    Pdf17,
    Pdf20,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfProfile {
    None,
    PdfA1a,
    PdfA1b,
    PdfA2a,
    PdfA2b,
    PdfA2u,
    PdfA3a,
    PdfA3b,
    PdfA3u,
    PdfA4,
    PdfA4e,
    PdfA4f,
    PdfX4,
    PdfUa1,
    PdfUa2,
    PdfVt1,
    Wtpdf1r,
    Wtpdf1a,
    Tagged,
}

impl PdfProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            PdfProfile::None => "none",
            PdfProfile::PdfA1a => "pdfa1a",
            PdfProfile::PdfA1b => "pdfa1b",
            PdfProfile::PdfA2a => "pdfa2a",
            PdfProfile::PdfA2b => "pdfa2b",
            PdfProfile::PdfA2u => "pdfa2u",
            PdfProfile::PdfA3a => "pdfa3a",
            PdfProfile::PdfA3b => "pdfa3b",
            PdfProfile::PdfA3u => "pdfa3u",
            PdfProfile::PdfA4 => "pdfa4",
            PdfProfile::PdfA4e => "pdfa4e",
            PdfProfile::PdfA4f => "pdfa4f",
            PdfProfile::PdfX4 => "pdfx4",
            PdfProfile::PdfUa1 => "pdfua1",
            PdfProfile::PdfUa2 => "pdfua2",
            PdfProfile::PdfVt1 => "pdfvt1",
            PdfProfile::Wtpdf1r => "wtpdf1r",
            PdfProfile::Wtpdf1a => "wtpdf1a",
            PdfProfile::Tagged => "tagged",
        }
    }

    pub(crate) fn emits_tagged_structure(self) -> bool {
        matches!(
            self,
            PdfProfile::Tagged
                | PdfProfile::PdfUa1
                | PdfProfile::PdfA1a
                | PdfProfile::PdfA2a
                | PdfProfile::PdfA3a
                | PdfProfile::PdfUa2
                | PdfProfile::Wtpdf1r
                | PdfProfile::Wtpdf1a
        )
    }

    pub(crate) fn requires_output_intent(self) -> bool {
        matches!(
            self,
            PdfProfile::PdfA1a
                | PdfProfile::PdfA1b
                | PdfProfile::PdfA2a
                | PdfProfile::PdfA2b
                | PdfProfile::PdfA2u
                | PdfProfile::PdfA3a
                | PdfProfile::PdfA3b
                | PdfProfile::PdfA3u
                | PdfProfile::PdfA4
                | PdfProfile::PdfA4e
                | PdfProfile::PdfA4f
                | PdfProfile::PdfX4
                | PdfProfile::PdfVt1
        )
    }

    pub(crate) fn requires_embedded_fonts(self) -> bool {
        matches!(
            self,
            PdfProfile::PdfA1a
                | PdfProfile::PdfA1b
                | PdfProfile::PdfA2a
                | PdfProfile::PdfA2b
                | PdfProfile::PdfA2u
                | PdfProfile::PdfA3a
                | PdfProfile::PdfA3b
                | PdfProfile::PdfA3u
                | PdfProfile::PdfA4
                | PdfProfile::PdfA4e
                | PdfProfile::PdfA4f
                | PdfProfile::PdfX4
                | PdfProfile::PdfUa1
                | PdfProfile::PdfUa2
                | PdfProfile::PdfVt1
                | PdfProfile::Wtpdf1r
                | PdfProfile::Wtpdf1a
        )
    }

    pub(crate) fn uses_pdfx_page_boxes(self) -> bool {
        matches!(self, PdfProfile::PdfX4 | PdfProfile::PdfVt1)
    }

    pub(crate) fn output_intent_subtype(self) -> &'static str {
        match self {
            PdfProfile::PdfX4 | PdfProfile::PdfVt1 => "GTS_PDFX",
            _ => "GTS_PDFA1",
        }
    }

    pub(crate) fn effective_pdf_version(self, requested: PdfVersion) -> PdfVersion {
        match self {
            PdfProfile::PdfX4 | PdfProfile::PdfVt1 => PdfVersion::Pdf16,
            PdfProfile::PdfA4 | PdfProfile::PdfA4e | PdfProfile::PdfA4f | PdfProfile::PdfUa2 => {
                PdfVersion::Pdf20
            }
            PdfProfile::Wtpdf1r | PdfProfile::Wtpdf1a => PdfVersion::Pdf20,
            _ => requested,
        }
    }

    pub(crate) fn uses_pdf20_structure_namespace(self) -> bool {
        matches!(
            self,
            PdfProfile::PdfUa2 | PdfProfile::Wtpdf1r | PdfProfile::Wtpdf1a
        )
    }

    pub(crate) fn is_pdfa4_family(self) -> bool {
        matches!(
            self,
            PdfProfile::PdfA4 | PdfProfile::PdfA4e | PdfProfile::PdfA4f
        )
    }
}

fn pdf_header_bytes(version: PdfVersion) -> &'static [u8] {
    match version {
        PdfVersion::Pdf16 => b"%PDF-1.6\n",
        PdfVersion::Pdf17 => b"%PDF-1.7\n",
        PdfVersion::Pdf20 => b"%PDF-2.0\n",
    }
}

#[path = "pdf_table.rs"]
mod table_structure;
#[path = "pdf_tagged_forms.rs"]
mod tagged_forms;
use tagged_forms::{FormTagContext, TagContentStream};

#[derive(Debug, Clone)]
struct TagRecord {
    page_index: usize,
    content_stream: TagContentStream,
    mcid: Option<u32>,
    role: String,
    alt: Option<String>,
    actual_text: Option<String>,
    scope: Option<String>,
    parent: Option<usize>,
    column_span: Option<u32>,
    row_span: Option<u32>,
    table_semantics: Option<Arc<crate::TableSemanticNode>>,
    table_document: usize,
    structure_id: Option<String>,
    list_numbering: Option<String>,
    html_figure_group: bool,
    link_source: Option<(usize, String)>,
    group_source: Option<(usize, Option<usize>, String)>,
    // Referenced HTML targets stay attached to their actual semantic content
    // while figure, table, list, and link normalizers rebuild the tree.
    destination_sources: Vec<(usize, String)>,
}

struct UnownedDestination {
    source: (usize, String),
    tag_document: usize,
    page_index: usize,
    next_tag_index: usize,
    parent: Option<usize>,
}

fn attach_unowned_destinations(records: &mut [TagRecord], destinations: Vec<UnownedDestination>) {
    let mut owned = records
        .iter()
        .flat_map(|record| record.destination_sources.iter().cloned())
        .collect::<std::collections::HashSet<_>>();
    for destination in destinations {
        if !owned.insert(destination.source.clone()) {
            continue;
        }
        // Empty anchors have no content of their own. Associate them with the
        // following semantic content, or the preceding content at the end of
        // a page. Never cross a repeated/recipient document's namespace.
        let find = |same_page: bool| {
            let eligible = |record: &TagRecord| {
                record.table_document == destination.tag_document
                    && (!same_page || record.page_index == destination.page_index)
            };
            records
                .iter()
                .enumerate()
                .skip(destination.next_tag_index)
                .find(|(_, record)| eligible(record))
                .or_else(|| {
                    records
                        .iter()
                        .enumerate()
                        .take(destination.next_tag_index)
                        .rev()
                        .find(|(_, record)| eligible(record))
                })
                .map(|(index, _)| index)
        };
        if let Some(mut owner) = destination
            .parent
            .or_else(|| find(true))
            .or_else(|| find(false))
        {
            while matches!(records[owner].role.as_str(), "Span" | "Link") {
                let Some(parent) = records[owner].parent else {
                    break;
                };
                owner = parent;
            }
            records[owner].destination_sources.push(destination.source);
        }
    }
}

fn take_structure_destinations(
    pending: &mut [Option<(usize, String)>],
    needs_document_destination: &mut bool,
    document: usize,
) -> Vec<(usize, String)> {
    let mut destinations: Vec<_> = pending.iter_mut().filter_map(Option::take).collect();
    if std::mem::take(needs_document_destination) {
        // An empty fragment targets this input document's first semantic
        // content, including each independent recipient in a combined job.
        destinations.push((document, String::new()));
    }
    destinations
}

fn normalize_shared_structure(mut records: Vec<TagRecord>) -> Vec<TagRecord> {
    let mut first = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let mut canonical: Vec<usize> = (0..records.len()).collect();
    for (index, record) in records.iter().enumerate() {
        if let Some(source) = &record.link_source {
            canonical[index] = *first.entry(source.clone()).or_insert(index);
        } else if let Some(source) = &record.group_source {
            debug_assert!(record.mcid.is_none());
            canonical[index] = *groups.entry(source.clone()).or_insert(index);
        }
    }
    for index in 0..records.len() {
        if canonical[index] != index {
            let destinations = std::mem::take(&mut records[index].destination_sources);
            records[canonical[index]]
                .destination_sources
                .extend(destinations);
        }
    }
    let mut compact = vec![0; records.len()];
    let mut next = 0;
    for (index, &owner) in canonical.iter().enumerate() {
        if owner == index {
            compact[index] = next;
            next += 1;
        }
    }
    for record in &mut records {
        record.parent = record.parent.map(|parent| compact[canonical[parent]]);
    }
    records
        .into_iter()
        .enumerate()
        .filter_map(|(index, record)| (canonical[index] == index).then_some(record))
        .collect()
}

fn list_attributes(tag: &TagRecord, pdf20: bool) -> Option<String> {
    if tag.role != "L" {
        return None;
    }
    let numbering = match tag.list_numbering.as_deref()? {
        name @ ("None" | "Disc" | "Circle" | "Square" | "Decimal" | "LowerRoman" | "UpperRoman"
        | "LowerAlpha" | "UpperAlpha") => name,
        // PDF 2.0 adds generic marker kinds. In PDF 1.7 the actual Lbl content
        // represents arbitrary markers; do not mislabel them as decimal/disc.
        name @ ("Ordered" | "Unordered" | "Description") if pdf20 => name,
        "Ordered" | "Unordered" | "Description" => "None",
        _ => return None,
    };
    Some(format!(" /A << /O /List /ListNumbering /{numbering} >>"))
}

fn apply_list_numbering(records: &mut [TagRecord], stack: &[usize], value: &str) {
    if let Some(record) = stack.last().and_then(|index| records.get_mut(*index)) {
        if record.role == "L" {
            record.list_numbering = Some(value.to_owned());
        }
    }
}

fn normalize_figure_structure(mut records: Vec<TagRecord>) -> Vec<TagRecord> {
    let mut children = vec![Vec::new(); records.len()];
    for (index, record) in records.iter().enumerate() {
        if let Some(parent) = record.parent.filter(|parent| *parent < records.len()) {
            children[parent].push(index);
        }
    }
    for index in 0..records.len() {
        if !records[index].html_figure_group
            || records[index].role != "Figure"
            || records[index].mcid.is_some()
            || records[index].alt.is_some()
            || records[index].actual_text.is_some()
        {
            continue;
        }
        let images = children[index]
            .iter()
            .copied()
            .filter(|child| records[*child].role != "Caption")
            .collect::<Vec<_>>();
        if let [image] = images.as_slice() {
            if records[*image].role == "Figure"
                && records[*image].mcid.is_some()
                && children[*image].is_empty()
            {
                // HTML's figure owns its caption. For a single-image figure,
                // lift the authored image alternative to that group and keep
                // the graphic's MCID as a Span child. Do not repeat its Alt or
                // infer descriptions from nearby text or the caption.
                records[index].alt = records[*image].alt.take();
                records[index].actual_text = records[*image].actual_text.take();
                records[*image].role = "Span".to_owned();
                continue;
            }
        }
        // HTML figure also accepts several independent illustrations, text,
        // tables, and code. Preserve that self-contained section and its
        // caption while keeping each illustration's own alternative. An Alt
        // for the whole group cannot be invented from those descriptions.
        records[index].role = "Sect".to_owned();
    }
    records
}

fn table_attributes(tag: &TagRecord) -> Option<String> {
    if !matches!(tag.role.as_str(), "TH" | "TD") {
        return None;
    }
    let mut attributes = String::new();
    if tag.role == "TH" {
        if let Some(scope @ ("Row" | "Column" | "Both")) = tag.scope.as_deref() {
            attributes.push_str(&format!(" /Scope /{scope}"));
        }
    }
    if let Some(span) = tag.column_span.filter(|span| *span > 1) {
        attributes.push_str(&format!(" /ColSpan {span}"));
    }
    if let Some(span) = tag.row_span.filter(|span| *span > 1) {
        attributes.push_str(&format!(" /RowSpan {span}"));
    }
    if let Some(node) = &tag.table_semantics {
        if let Some(headers) = &node.header_cells {
            let ids = headers
                .iter()
                .map(|cell| {
                    format!(
                        "({})",
                        table_structure::cell_id(tag.table_document, node.table_key, *cell)
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            attributes.push_str(&format!(" /Headers [{ids}]"));
        }
    }
    // ISO 32000 Table-owner attributes live under StructElem /A. Scope is
    // limited to Row/Column/Both; HTML rowgroup/colgroup are not PDF names.
    // Headers requires structure-element ID byte strings and an IDTree, not
    // indirect object references guessed from the first header in a column.
    (!attributes.is_empty()).then(|| format!(" /A << /O /Table{attributes} >>"))
}

fn normalize_definition_list_structure(records: Vec<TagRecord>) -> Vec<TagRecord> {
    if records.is_empty() {
        return records;
    }

    let mut children = vec![Vec::new(); records.len()];
    let mut roots = Vec::new();
    for (index, record) in records.iter().enumerate() {
        if let Some(parent) = record.parent.filter(|parent| *parent < records.len()) {
            children[parent].push(index);
        } else {
            roots.push(index);
        }
    }

    fn synthetic_record(role: &str, parent: Option<usize>, page_index: usize) -> TagRecord {
        TagRecord {
            page_index,
            content_stream: TagContentStream::Page,
            mcid: None,
            role: role.to_string(),
            alt: None,
            actual_text: None,
            scope: None,
            parent,
            column_span: None,
            row_span: None,
            table_semantics: None,
            table_document: 0,
            structure_id: None,
            list_numbering: (role == "L").then(|| "Description".to_owned()),
            html_figure_group: false,
            link_source: None,
            group_source: None,
            destination_sources: Vec::new(),
        }
    }

    fn append_existing(
        old_index: usize,
        parent: Option<usize>,
        records: &[TagRecord],
        children: &[Vec<usize>],
        normalized: &mut Vec<TagRecord>,
    ) {
        let role = records[old_index].role.clone();
        let new_index = normalized.len();
        let mut record = records[old_index].clone();
        record.parent = parent;
        normalized.push(record);
        append_children(
            &children[old_index],
            Some(new_index),
            Some(role.as_str()),
            records,
            children,
            normalized,
        );
    }

    fn append_definition_items(
        items: &[usize],
        list_parent: usize,
        records: &[TagRecord],
        children: &[Vec<usize>],
        normalized: &mut Vec<TagRecord>,
    ) {
        let mut start = 0usize;
        while start < items.len() {
            let mut end = start;
            let mut has_body = false;
            while end < items.len() {
                let role = records[items[end]].role.as_str();
                if end > start && role == "Lbl" && has_body {
                    break;
                }
                has_body |= role == "LBody";
                end += 1;
            }

            let page_index = records[items[start]].page_index;
            let item_parent = normalized.len();
            normalized.push(synthetic_record("LI", Some(list_parent), page_index));
            for old_index in &items[start..end] {
                append_existing(*old_index, Some(item_parent), records, children, normalized);
            }
            start = end;
        }
    }

    fn append_children(
        siblings: &[usize],
        parent: Option<usize>,
        parent_role: Option<&str>,
        records: &[TagRecord],
        children: &[Vec<usize>],
        normalized: &mut Vec<TagRecord>,
    ) {
        let mut index = 0usize;
        while index < siblings.len() {
            let old_index = siblings[index];
            let role = records[old_index].role.as_str();
            let is_definition_part = matches!(role, "Lbl" | "LBody");
            if is_definition_part && parent_role != Some("LI") {
                let mut end = index + 1;
                while end < siblings.len()
                    && matches!(records[siblings[end]].role.as_str(), "Lbl" | "LBody")
                {
                    end += 1;
                }
                let run = &siblings[index..end];
                let list_parent = if parent_role == Some("L") {
                    parent.expect("an L structure element has a normalized parent index")
                } else {
                    let list_index = normalized.len();
                    normalized.push(synthetic_record("L", parent, records[run[0]].page_index));
                    list_index
                };
                append_definition_items(run, list_parent, records, children, normalized);
                index = end;
                continue;
            }

            append_existing(old_index, parent, records, children, normalized);
            index += 1;
        }
    }

    let mut normalized = Vec::with_capacity(records.len());
    append_children(&roots, None, None, &records, &children, &mut normalized);
    normalized
}

fn command_paints_nontext_content(command: &Command) -> bool {
    matches!(
        command,
        Command::ApplyBackdropFilter { .. }
            | Command::ShadingFill(_)
            | Command::MoveTo { .. }
            | Command::LineTo { .. }
            | Command::CurveTo { .. }
            | Command::ClosePath
            | Command::Fill
            | Command::FillEvenOdd
            | Command::Stroke
            | Command::FillStroke
            | Command::FillStrokeEvenOdd
            | Command::DrawRect { .. }
            | Command::DrawImage { .. }
            | Command::DrawForm { .. }
            | Command::DrawFilteredForm { .. }
            | Command::DrawMaskedForm { .. }
    )
}

fn command_paints_text_content(command: &Command) -> bool {
    matches!(
        command,
        Command::DrawString { .. }
            | Command::DrawStringTransformed { .. }
            | Command::DrawGlyphRun { .. }
            | Command::DrawSyntheticBoldGlyphRun { .. }
    )
}

#[derive(Debug, Clone)]
pub struct OutputIntent {
    pub icc_profile: Vec<u8>,
    pub n_components: u8,
    pub identifier: String,
    pub info: Option<String>,
}

impl OutputIntent {
    pub fn new(
        icc_profile: Vec<u8>,
        n_components: u8,
        identifier: impl Into<String>,
        info: Option<String>,
    ) -> Self {
        Self {
            icc_profile,
            n_components,
            identifier: identifier.into(),
            info,
        }
    }
}

const PDF_CATALOG_ID: usize = 1;
const PDF_PAGES_ID: usize = 2;
const PDF_RESOURCES_ID: usize = 3;
const PDF_FILTER_RASTER_DPI: u32 = 300;

// Keep the page tree shallow but avoid huge /Kids arrays for large outputs.
const PDF_PAGE_NODE_MAX_KIDS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ShapedCommands {
    Array(Arc<str>),
    Devanagari {
        actual_text: Arc<str>,
        // (visual glyph index, x in font units), in source order.
        positions: Arc<[(usize, i64)]>,
        components: Arc<BTreeMap<u16, String>>,
        spellings: Arc<indic::Spellings>,
    },
}

#[derive(Clone)]
pub(crate) struct ShapedText {
    commands: ShapedCommands,
    glyph_map: Arc<BTreeMap<u16, String>>,
    glyph_map_is_direct_ascii: bool,
    units_per_em: u16,
    glyphs: Arc<[crate::text_shape::ShapedGlyph]>,
    default_advances: Arc<[i32]>,
}

impl ShapedText {
    fn needs_document_codes(&self) -> bool {
        matches!(&self.commands, ShapedCommands::Devanagari { spellings, .. }
            if !spellings.by_offset.is_empty())
    }

    fn append_commands(
        &self,
        out: &mut String,
        font_size: Pt,
        mut sources: Option<&mut GlyphSources>,
    ) {
        use std::fmt::Write as _;
        let (actual_text, positions, spellings) = match &self.commands {
            ShapedCommands::Array(tj) => return out.push_str(tj),
            ShapedCommands::Devanagari {
                actual_text,
                positions,
                spellings,
                ..
            } => (actual_text, positions, spellings),
        };

        // ActualText preserves authored joiners and one-to-many substitutions.
        // Readers using only ToUnicode also benefit from logical glyph order.
        // Place each glyph at its shaped x, using character spacing to advance
        // to the next origin without introducing synthetic word spaces.
        let points = |units: i64| {
            let em = i128::from(self.units_per_em);
            let scaled = i128::from(units) * i128::from(font_size.to_milli_i64()) * 1000;
            let rounded = (scaled + scaled.signum() * (em / 2)) / em;
            format_fixed(rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64, 6)
        };
        let _ = writeln!(out, "/Span <</ActualText {actual_text}>> BDC");
        let x = positions[0].1;
        if x != 0 {
            let _ = writeln!(out, "{} 0 Td", points(x));
        }
        let mut spacing = 0;
        let mut rise = 0;
        for (i, &(index, x)) in positions.iter().enumerate() {
            let glyph = &self.glyphs[index];
            let next = positions.get(i + 1).map_or(0, |&(_, next_x)| {
                next_x - x - i64::from(self.default_advances[index])
            });
            if next != spacing {
                let _ = write!(out, "{} Tc ", points(next));
                spacing = next;
            }
            if glyph.y_offset != rise {
                let _ = write!(out, "{} Ts ", points(i64::from(glyph.y_offset)));
                rise = glyph.y_offset;
            }
            let code = sources
                .as_deref_mut()
                .map_or(glyph.glyph_id, |map| map.code_for(glyph, spellings));
            let _ = writeln!(out, "<{code:04X}> Tj");
        }
        if rise != 0 {
            out.push_str("0 Ts\n");
        }
        out.push_str("EMC\n");
    }

    pub(crate) fn components(&self) -> Option<&BTreeMap<u16, String>> {
        match &self.commands {
            ShapedCommands::Devanagari { components, .. } if !components.is_empty() => {
                Some(components)
            }
            _ => None,
        }
    }

    pub(crate) fn for_each_glyph_source(&self, text: &str, mut visit: impl FnMut(u16, &str)) {
        if self.glyph_map_is_direct_ascii {
            debug_assert!(text.is_ascii());
            for glyph in self.glyphs.iter() {
                let start = glyph.cluster as usize;
                if let Some(value) = text.get(start..start.saturating_add(1)) {
                    visit(glyph.glyph_id, value);
                }
            }
        } else {
            for (glyph_id, value) in self.glyph_map.iter() {
                visit(*glyph_id, value);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct CompiledFlowShapeCache {
    fonts: RwLock<HashMap<String, Arc<CompiledNumericFontShader>>>,
    full_shapes: RwLock<HashMap<String, Arc<ShapedText>>>,
}

pub(crate) struct CompiledNumericFontShader {
    data: Arc<[u8]>,
    units_per_em: u16,
    digit_glyphs: [u16; 10],
    digit_advances: [i32; 10],
    pair_shapes: Box<[OnceLock<Option<CompiledNumericPair>>]>,
}

#[derive(Clone, Copy)]
struct CompiledNumericPair {
    first_glyph: u16,
    second_glyph: u16,
    first_advance: i32,
    first_default_advance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamFontKind {
    Type1,
    TrueTypeWinAnsi,
    TrueTypeIdentityH,
}

// Keep the paint-fit evaluator on the same font-selection path as the writer.
fn stream_font_selection<'a>(
    registry: Option<&'a FontRegistry>,
    options: &PdfOptions,
    logical_name: &str,
) -> io::Result<(StreamFontKind, FontEncoding, Option<&'a [u8]>)> {
    if options.pdf_profile.requires_embedded_fonts() {
        let Some(registry) = registry else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} requires a font registry for embedded font resolution",
                    options.pdf_profile.as_str(),
                ),
            ));
        };
        let Some(font) = registry.resolve(logical_name) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} requires embedded fonts; unresolved font '{}'. register an embeddable font asset.",
                    options.pdf_profile.as_str(),
                    logical_name,
                ),
            ));
        };
        return Ok(if options.unicode_support {
            (
                StreamFontKind::TrueTypeIdentityH,
                FontEncoding::IdentityH,
                Some(font.data.as_slice()),
            )
        } else {
            (StreamFontKind::TrueTypeWinAnsi, FontEncoding::WinAnsi, None)
        });
    }
    if !is_base14_font(logical_name) && options.unicode_support {
        if let Some(font) = registry.and_then(|registry| registry.resolve(logical_name)) {
            return Ok((
                StreamFontKind::TrueTypeIdentityH,
                FontEncoding::IdentityH,
                Some(font.data.as_slice()),
            ));
        }
    }
    Ok((StreamFontKind::Type1, FontEncoding::WinAnsi, None))
}

pub(crate) fn uses_win_ansi(registry: &FontRegistry, options: &PdfOptions, name: &str) -> bool {
    matches!(
        stream_font_selection(Some(registry), options, name),
        Ok((_, FontEncoding::WinAnsi, _))
    )
}

// One glyph can represent a complete character in one run and part of a
// decomposed character in another. Preserve both for subsetting, preferring
// the direct source in ToUnicode regardless of page or worker order.
#[derive(Clone, Default)]
pub(crate) struct GlyphSources {
    pub(crate) direct: BTreeMap<u16, String>,
    components: BTreeMap<u16, String>,
    aliases: BTreeMap<(u16, String), u16>,
}

impl GlyphSources {
    pub(crate) fn add_components(&mut self, components: &BTreeMap<u16, String>) {
        for (&gid, text) in components {
            self.components.entry(gid).or_insert_with(|| text.clone());
        }
    }

    fn include(&mut self, shaped: &ShapedText) {
        for (&gid, text) in shaped.glyph_map.iter() {
            self.direct.entry(gid).or_insert_with(|| text.clone());
        }
        if let Some(components) = shaped.components() {
            self.add_components(components);
        }
    }

    fn len(&self) -> usize {
        self.direct.len()
            + self
                .components
                .keys()
                .filter(|id| !self.direct.contains_key(*id))
                .count()
    }

    fn resolved(&self) -> BTreeMap<u16, String> {
        let mut sources = self.direct.clone();
        for (&gid, text) in &self.components {
            sources.entry(gid).or_insert_with(|| text.clone());
        }
        sources
    }
}

struct StreamFont<'a> {
    logical_name: String,
    resource: String,
    encoding: FontEncoding,
    start_id: usize,
    kind: StreamFontKind,
    glyph_map: GlyphSources,
    font_data: Option<&'a [u8]>,
    color: Option<Box<color::Forms<'a>>>,
}

// Negative letter spacing can make readers treat separate, overlapping
// text objects for a repeated character as one duplicate mark. Keep the
// exact origins in a single text object. Cross only identical, balanced
// paint/text pairs with no font, color, tag or transformation changes.
fn overlapping_bold_copy(commands: &[Command], index: usize) -> Option<(usize, Pt)> {
    use Command::*;
    let [
        DrawSyntheticBoldGlyphRun {
            x,
            y,
            glyph_ids,
            advances,
            offsets,
            stroke_width,
        },
        RestoreState,
        SaveState,
        SetTextRenderingMode(3),
        DrawString { x: tx, y: ty, text },
        RestoreState,
        SetTextRenderingMode(0),
        SaveState,
        rest @ ..,
    ] = &commands[index..]
    else {
        return None;
    };
    let rest = match (&commands[..index], rest) {
        ([.., SaveState, SetStrokeColor(a)], [SetStrokeColor(b), tail @ ..]) if a == b => tail,
        ([.., SaveState], tail) => tail,
        _ => return None,
    };
    let [
        DrawSyntheticBoldGlyphRun {
            x: right,
            y: top,
            glyph_ids: ids,
            advances: steps,
            offsets: shifts,
            stroke_width: weight,
        },
        RestoreState,
        SaveState,
        SetTextRenderingMode(3),
        DrawString {
            x: next_x,
            y: next_y,
            text: next_text,
        },
        RestoreState,
        SetTextRenderingMode(0),
        ..,
    ] = rest
    else {
        return None;
    };
    if x != tx
        || right != next_x
        || y != top
        || ty != next_y
        || text != next_text
        || glyph_ids != ids
        || advances != steps
        || offsets != shifts
        || stroke_width != weight
        || right <= x
        || *right - *x >= advances.first()?.0
    {
        return None;
    }
    Some((commands.len() - rest.len(), *right))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Type3Encoding {
    GlyphPage(u8),
    Ascii,
}

struct Type3StreamFont {
    logical_name: String,
    resource: String,
    font_id: usize,
    encoding: Type3Encoding,
    glyphs: BTreeMap<u8, u16>,
    ligatures: BoldLigatures,
    synthetic_bold_millionths: u32,
}

/// Reserve codes 0x80..=0xff for multi-character ASCII clusters.
/// Use the source and glyph together: a font can map distinct sequences to
/// the same outline, or choose a different outline for the same text.
#[derive(Clone, Default)]
struct BoldLigatures(Vec<(u16, String)>);

impl BoldLigatures {
    fn source(&self, code: u8) -> String {
        if code.is_ascii() {
            char::from(code).to_string()
        } else {
            self.0[usize::from(code - 128)].1.clone()
        }
    }

    fn intern(&mut self, gid: u16, source: &str) -> Option<u8> {
        let slot = self.0.iter().position(|(id, s)| *id == gid && s == source);
        let code = u8::try_from(128 + slot.unwrap_or(self.0.len())).ok()?;
        if slot.is_none() {
            self.0.push((gid, source.to_owned()));
        }
        Some(code)
    }

    // Verify the exact shape that supplied the paint commands. Only one
    // glyph per strictly increasing cluster can carry its own text here.
    fn encode(&mut self, data: &[u8], encoded: &str, glyph_ids: &[u16]) -> Option<Vec<u8>> {
        let text = crate::text_shape::decode_shape_options(encoded).1;
        let glyphs = crate::text_shape::shape(data, encoded)?.glyphs;
        if glyphs.len() != glyph_ids.len() || glyphs.first()?.cluster != 0 {
            return None;
        }
        let mut codes = Vec::with_capacity(glyphs.len());
        for (i, glyph) in glyphs.iter().enumerate() {
            let end = glyphs.get(i + 1).map_or(text.len(), |g| g.cluster as usize);
            let source = text.get(glyph.cluster as usize..end)?;
            if source.is_empty() || glyph.glyph_id != glyph_ids[i] {
                return None;
            }
            codes.push(if source.len() == 1 {
                source.as_bytes()[0]
            } else {
                self.intern(glyph.glyph_id, source)?
            });
        }
        Some(codes)
    }
}

impl StreamFont<'_> {
    fn font_object_id(&self) -> usize {
        match self.kind {
            StreamFontKind::Type1 => self.start_id,
            StreamFontKind::TrueTypeWinAnsi => self.start_id + 2,
            StreamFontKind::TrueTypeIdentityH => self.start_id + 4,
        }
    }
}

struct PdfPageNode {
    id: usize,
    kids: Vec<usize>,
}

enum BindingContentSegment {
    Static(Box<[u8]>),
    Slot(usize),
}

struct BindingPageProgram {
    static_content_id: usize,
    static_content_len: usize,
    geometry: PageGeometry,
    dynamic: BindingDynamicProgram,
}

enum BindingDynamicProgram {
    Patched {
        segments: Vec<BindingContentSegment>,
        capacity: usize,
    },
    Commands(Page),
}

struct CompiledBindingPage {
    static_page: Page,
    overlay_page: Page,
    dynamic_slot_occurrences: usize,
}

/// Immutable command partition produced once for a compiled template.
///
/// PDF resource names and object identifiers remain linker-owned, but the expensive semantic
/// walk that separates static paint from patchable slot paint does not need to run for every
/// binding batch.
pub(crate) struct CompiledBindingPlan {
    pages: Vec<CompiledBindingPage>,
    slot_lookup: HashMap<String, usize>,
    static_command_count: usize,
    overlay_command_count: usize,
}

impl CompiledBindingPlan {
    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub(crate) fn command_count(&self) -> usize {
        self.static_command_count
            .saturating_add(self.overlay_command_count)
    }
}

fn compile_binding_content_segments(
    content: &str,
    slot_lookup: &HashMap<String, usize>,
) -> (Vec<BindingContentSegment>, usize, usize) {
    let bytes = content.as_bytes();
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    let mut search = 0usize;
    let mut occurrences = 0usize;
    let mut static_bytes = 0usize;

    while search + 3 < bytes.len() {
        let Some(relative_start) = bytes[search..].windows(2).position(|pair| pair == b"{{") else {
            break;
        };
        let start = search + relative_start;
        let Some(relative_end) = bytes[start + 2..].windows(2).position(|pair| pair == b"}}")
        else {
            break;
        };
        let end = start + 2 + relative_end;
        let name = std::str::from_utf8(&bytes[start + 2..end])
            .ok()
            .map(str::trim);
        let Some(slot_index) = name.and_then(|name| slot_lookup.get(name)).copied() else {
            search = start + 2;
            continue;
        };
        if start > cursor {
            let value = bytes[cursor..start].to_vec().into_boxed_slice();
            static_bytes = static_bytes.saturating_add(value.len());
            segments.push(BindingContentSegment::Static(value));
        }
        segments.push(BindingContentSegment::Slot(slot_index));
        occurrences = occurrences.saturating_add(1);
        cursor = end + 2;
        search = cursor;
    }
    if cursor < bytes.len() {
        let value = bytes[cursor..].to_vec().into_boxed_slice();
        static_bytes = static_bytes.saturating_add(value.len());
        segments.push(BindingContentSegment::Static(value));
    }
    (segments, occurrences, static_bytes)
}

fn append_binding_value(out: &mut Vec<u8>, value: &str) {
    if value.is_ascii() {
        for byte in value.bytes() {
            match byte {
                b'\\' => out.extend_from_slice(b"\\\\"),
                b'(' => out.extend_from_slice(b"\\("),
                b')' => out.extend_from_slice(b"\\)"),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\r' => out.extend_from_slice(b"\\r"),
                0x00..=0x1f | 0x7f => {
                    out.push(b'\\');
                    out.push(b'0' + ((byte >> 6) & 0x07));
                    out.push(b'0' + ((byte >> 3) & 0x07));
                    out.push(b'0' + (byte & 0x07));
                }
                _ => out.push(byte),
            }
        }
    } else {
        let encoded = encode_winansi_pdf_string(value);
        out.extend_from_slice(encoded.text.as_bytes());
    }
}

fn instantiate_binding_content(
    segments: &[BindingContentSegment],
    columns: &[&[String]],
    row: usize,
    out: &mut Vec<u8>,
) {
    out.clear();
    for segment in segments {
        match segment {
            BindingContentSegment::Static(value) => out.extend_from_slice(value),
            BindingContentSegment::Slot(slot_index) => {
                append_binding_value(out, &columns[*slot_index][row]);
            }
        }
    }
}

pub(crate) fn instantiate_binding_text(
    template: &str,
    slot_lookup: &HashMap<String, usize>,
    columns: &[&[String]],
    row: usize,
) -> String {
    let spans = crate::binding_slot_spans(template);
    if spans.is_empty() {
        return template.to_string();
    }

    let mut output = String::with_capacity(template.len().saturating_add(32));
    let mut cursor = 0usize;
    for (start, end, name) in spans {
        output.push_str(&template[cursor..start]);
        if let Some(slot_index) = slot_lookup.get(name) {
            output.push_str(&columns[*slot_index][row]);
        } else {
            output.push_str(&template[start..end]);
        }
        cursor = end;
    }
    output.push_str(&template[cursor..]);
    output
}

fn instantiate_binding_overlay_page(
    template: &Page,
    slot_lookup: &HashMap<String, usize>,
    columns: &[&[String]],
    row: usize,
) -> Page {
    let commands = template
        .commands
        .iter()
        .map(|command| match command {
            Command::DrawString { x, y, text } => Command::DrawString {
                x: *x,
                y: *y,
                text: instantiate_binding_text(text, slot_lookup, columns, row),
            },
            Command::DrawStringTransformed {
                x,
                y,
                text,
                m00,
                m01,
                m10,
                m11,
            } => Command::DrawStringTransformed {
                x: *x,
                y: *y,
                text: instantiate_binding_text(text, slot_lookup, columns, row),
                m00: *m00,
                m01: *m01,
                m10: *m10,
                m11: *m11,
            },
            _ => command.clone(),
        })
        .collect();
    Page { commands }
}

fn binding_overlay_uses_registered_font(page: &Page, registry: Option<&FontRegistry>) -> bool {
    let Some(registry) = registry else {
        return false;
    };
    let mut font_name = "Helvetica".to_string();
    let mut stack = Vec::new();
    for command in &page.commands {
        match command {
            Command::SaveState => stack.push(font_name.clone()),
            Command::RestoreState => {
                if let Some(saved) = stack.pop() {
                    font_name = saved;
                }
            }
            Command::SetFontName(value) => font_name.clone_from(value),
            Command::DrawString { text, .. } | Command::DrawStringTransformed { text, .. }
                if !crate::binding_slot_names(text).is_empty()
                    && registry.resolve(&font_name).is_some() =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

#[derive(Clone)]
struct BindingPaintState {
    font_name: String,
    font_size: Pt,
    line_width: Pt,
    fill: Color,
    stroke: Color,
    opacity_fill: f32,
    opacity_stroke: f32,
    blend_mode: MixBlendMode,
    text_rendering_mode: u8,
}

impl Default for BindingPaintState {
    fn default() -> Self {
        Self {
            font_name: "Helvetica".to_string(),
            font_size: Pt::from_f32(12.0),
            line_width: Pt::from_f32(1.0),
            fill: Color::BLACK,
            stroke: Color::BLACK,
            opacity_fill: 1.0,
            opacity_stroke: 1.0,
            blend_mode: MixBlendMode::Normal,
            text_rendering_mode: 0,
        }
    }
}

fn commands_contain_binding_marker(commands: &[Command]) -> bool {
    commands.iter().any(|command| match command {
        Command::DrawString { text, .. } | Command::DrawStringTransformed { text, .. } => {
            !crate::binding_slot_names(text).is_empty()
        }
        Command::DefineForm { commands, .. } | Command::DefineIsolatedForm { commands, .. } => {
            commands_contain_binding_marker(commands)
        }
        _ => false,
    })
}

fn commands_contain_filtered_form(commands: &[Command]) -> bool {
    commands.iter().any(|command| match command {
        Command::DrawFilteredForm { .. } => true,
        Command::DefineForm { commands, .. } | Command::DefineIsolatedForm { commands, .. } => {
            commands_contain_filtered_form(commands)
        }
        _ => false,
    })
}

fn binding_static_commands(
    commands: &[Command],
    slot_lookup: &HashMap<String, usize>,
) -> Vec<Command> {
    commands
        .iter()
        .filter(|command| match command {
            Command::DrawString { text, .. } | Command::DrawStringTransformed { text, .. } => {
                !crate::binding_slot_names(text)
                    .iter()
                    .any(|name| slot_lookup.contains_key(*name))
            }
            _ => true,
        })
        .cloned()
        .collect()
}

fn binding_overlay_commands(
    commands: &[Command],
    slot_lookup: &HashMap<String, usize>,
) -> io::Result<(Vec<Command>, Vec<usize>)> {
    let mut state = BindingPaintState::default();
    let mut stack = Vec::new();
    // Dynamic text is painted in a compact page overlay after immutable page paint. Preserve the
    // active page-space transform and clip program so fixed-geometry slots can execute there
    // without replaying layout or retaining the complete display list. Each SaveState records a
    // bytecode checkpoint; RestoreState discards only the state compiled inside that scope.
    let mut coordinate_program = Vec::<Command>::new();
    let mut coordinate_stack = Vec::<usize>::new();
    let mut current_path = Vec::<Command>::new();
    let mut overlay = Vec::new();
    let mut counts = vec![0usize; slot_lookup.len()];

    for command in commands {
        match command {
            Command::SaveState => {
                stack.push(state.clone());
                coordinate_stack.push(coordinate_program.len());
            }
            Command::RestoreState => {
                if let Some(saved) = stack.pop() {
                    state = saved;
                }
                if let Some(checkpoint) = coordinate_stack.pop() {
                    coordinate_program.truncate(checkpoint);
                }
            }
            command @ (Command::Translate(..)
            | Command::CssTransformOrigin { .. }
            | Command::Scale(..)
            | Command::Rotate(..)
            | Command::ConcatMatrix { .. }
            | Command::ClipRect { .. }) => coordinate_program.push((*command).clone()),
            command @ (Command::MoveTo { .. }
            | Command::LineTo { .. }
            | Command::CurveTo { .. }
            | Command::ClosePath) => current_path.push((*command).clone()),
            command @ Command::ClipPath { .. } => {
                coordinate_program.append(&mut current_path);
                coordinate_program.push((*command).clone());
            }
            Command::Fill
            | Command::FillEvenOdd
            | Command::Stroke
            | Command::FillStroke
            | Command::FillStrokeEvenOdd => current_path.clear(),
            Command::SetFillColor(value) => state.fill = *value,
            Command::SetStrokeColor(value) => state.stroke = *value,
            Command::SetOpacity { fill, stroke } => {
                state.opacity_fill = *fill;
                state.opacity_stroke = *stroke;
            }
            Command::SetBlendMode { mode } => state.blend_mode = *mode,
            Command::SetFontName(value) => state.font_name.clone_from(value),
            Command::SetFontSize(value) => state.font_size = *value,
            Command::SetLineWidth(value) => state.line_width = *value,
            Command::SetTextRenderingMode(value) => state.text_rendering_mode = *value,
            Command::DefineForm { commands, .. } | Command::DefineIsolatedForm { commands, .. }
                if commands_contain_binding_marker(commands) =>
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "compiled binding slots inside form XObjects are not supported",
                ));
            }
            Command::DrawString { x, y, text } => {
                let names = crate::binding_slot_names(text);
                if names.is_empty() {
                    continue;
                }
                let slot_indices = names
                    .iter()
                    .filter_map(|name| slot_lookup.get(*name).copied())
                    .collect::<Vec<_>>();
                if slot_indices.is_empty() {
                    continue;
                }
                for slot_index in slot_indices {
                    counts[slot_index] = counts[slot_index].saturating_add(1);
                }
                overlay.push(Command::SaveState);
                overlay.extend(coordinate_program.iter().cloned());
                overlay.push(Command::SetFillColor(state.fill));
                overlay.push(Command::SetStrokeColor(state.stroke));
                if state.opacity_fill < 1.0 || state.opacity_stroke < 1.0 {
                    overlay.push(Command::SetOpacity {
                        fill: state.opacity_fill,
                        stroke: state.opacity_stroke,
                    });
                }
                if state.blend_mode != MixBlendMode::Normal {
                    overlay.push(Command::SetBlendMode {
                        mode: state.blend_mode,
                    });
                }
                overlay.push(Command::SetFontName(state.font_name.clone()));
                overlay.push(Command::SetFontSize(state.font_size));
                overlay.push(Command::SetLineWidth(state.line_width));
                if state.text_rendering_mode != 0 {
                    overlay.push(Command::SetTextRenderingMode(state.text_rendering_mode));
                }
                overlay.push(Command::DrawString {
                    x: *x,
                    y: *y,
                    text: text.clone(),
                });
                overlay.push(Command::RestoreState);
            }
            Command::DrawStringTransformed {
                x,
                y,
                text,
                m00,
                m01,
                m10,
                m11,
            } => {
                let names = crate::binding_slot_names(text);
                if names.is_empty() {
                    continue;
                }
                let slot_indices = names
                    .iter()
                    .filter_map(|name| slot_lookup.get(*name).copied())
                    .collect::<Vec<_>>();
                if slot_indices.is_empty() {
                    continue;
                }
                for slot_index in slot_indices {
                    counts[slot_index] = counts[slot_index].saturating_add(1);
                }
                overlay.push(Command::SaveState);
                overlay.extend(coordinate_program.iter().cloned());
                overlay.push(Command::SetFillColor(state.fill));
                overlay.push(Command::SetStrokeColor(state.stroke));
                if state.opacity_fill < 1.0 || state.opacity_stroke < 1.0 {
                    overlay.push(Command::SetOpacity {
                        fill: state.opacity_fill,
                        stroke: state.opacity_stroke,
                    });
                }
                if state.blend_mode != MixBlendMode::Normal {
                    overlay.push(Command::SetBlendMode {
                        mode: state.blend_mode,
                    });
                }
                overlay.push(Command::SetFontName(state.font_name.clone()));
                overlay.push(Command::SetFontSize(state.font_size));
                overlay.push(Command::SetLineWidth(state.line_width));
                if state.text_rendering_mode != 0 {
                    overlay.push(Command::SetTextRenderingMode(state.text_rendering_mode));
                }
                overlay.push(Command::DrawStringTransformed {
                    x: *x,
                    y: *y,
                    text: text.clone(),
                    m00: *m00,
                    m01: *m01,
                    m10: *m10,
                    m11: *m11,
                });
                overlay.push(Command::RestoreState);
            }
            _ => {}
        }
    }
    Ok((overlay, counts))
}

pub(crate) fn compile_binding_plan(
    document: &Document,
    binding_slots: &[String],
) -> io::Result<CompiledBindingPlan> {
    let slot_lookup = binding_slots
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), index))
        .collect::<HashMap<_, _>>();
    let mut total_slot_counts = vec![0usize; binding_slots.len()];
    let mut pages = Vec::with_capacity(document.pages.len());
    let mut static_command_count = 0usize;
    let mut overlay_command_count = 0usize;

    for page in &document.pages {
        let (overlay_commands, page_slot_counts) =
            binding_overlay_commands(&page.commands, &slot_lookup)?;
        let static_commands = binding_static_commands(&page.commands, &slot_lookup);
        let dynamic_slot_occurrences = page_slot_counts.iter().copied().sum();
        for (total, count) in total_slot_counts
            .iter_mut()
            .zip(page_slot_counts.iter().copied())
        {
            *total = total.saturating_add(count);
        }
        static_command_count = static_command_count.saturating_add(static_commands.len());
        overlay_command_count = overlay_command_count.saturating_add(overlay_commands.len());
        pages.push(CompiledBindingPage {
            static_page: Page {
                commands: static_commands,
            },
            overlay_page: Page {
                commands: overlay_commands,
            },
            dynamic_slot_occurrences,
        });
    }

    for (index, count) in total_slot_counts.into_iter().enumerate() {
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "compiled binding slot {:?} is not a page-local text command",
                    binding_slots[index]
                ),
            ));
        }
    }

    Ok(CompiledBindingPlan {
        pages,
        slot_lookup,
        static_command_count,
        overlay_command_count,
    })
}

#[derive(Clone)]
struct PendingLinkAnnotation {
    object_id: usize,
    page_index: usize,
    source: (usize, String),
    link: Link,
    destination: Option<(usize, crate::pdf_link_geometry::Point)>,
    destination_structure: Option<usize>,
    struct_parent: Option<usize>,
}

pub(crate) struct PdfStreamWriter<'a, W: Write> {
    writer: IdentityWriter<'a, W>,
    offset: usize,
    offsets: Vec<usize>, // index by object id; 0 is the free object.
    next_id: usize,
    page_size: Size,
    options: PdfOptions,
    registry: Option<&'a FontRegistry>,
    debug: Option<std::sync::Arc<crate::debug::DebugLogger>>,
    perf: Option<std::sync::Arc<PerfLogger>>,

    // Resources
    fonts: BTreeMap<String, StreamFont<'a>>,
    next_font_resource: usize,
    type3_fonts: BTreeMap<(String, Type3Encoding, u32), Type3StreamFont>,
    next_type3_resource: usize,
    current_doc_id: usize,
    current_tag_document: usize,
    current_link_document: usize,
    link_annotations: Vec<PendingLinkAnnotation>,
    page_link_annotations: BTreeMap<usize, Vec<usize>>,
    source_link_annotations: BTreeMap<(usize, String), Vec<usize>>,
    page_source_link_annotation: BTreeMap<(usize, String), usize>,
    doc_font_usage: BTreeMap<usize, BTreeSet<String>>,

    image_resources: Vec<(String, usize)>,
    image_name_map: HashMap<String, String>,
    image_crop_map: HashMap<String, Option<ResolvedImageSourceCrop>>,
    image_content_map: HashMap<u64, (String, usize)>,
    next_image_index: usize,
    image_bytes_total: usize,

    form_resources: Vec<(String, usize)>,
    glyph_form_map: BTreeMap<(String, u16, u32), String>,
    form_name_map: HashMap<String, String>,
    form_content_map: HashMap<u64, (String, usize)>,
    form_size_map: HashMap<String, Size>,
    form_definition_map: HashMap<String, (Pt, Pt, Vec<Command>)>,
    form_isolated_map: HashMap<String, bool>,
    masked_form_raster_cache: HashMap<String, Option<crate::raster::FilteredFormRaster>>,
    mask_coverage_raster_cache: HashMap<String, Option<crate::raster::MaskCoverageRaster>>,
    mask_coverage_gs_map: HashMap<String, String>,
    next_form_index: usize,

    gs_resources: Vec<(String, usize)>,
    gs_name_map: HashMap<(u16, u16), String>,
    gs_blend_name_map: HashMap<MixBlendMode, String>,
    next_gs_index: usize,

    shading_resources: Vec<(String, usize)>,
    shading_name_map: HashMap<u64, String>,
    shading_alpha_gs_map: HashMap<u64, String>,
    next_shading_index: usize,

    optional_content_names: BTreeSet<String>,

    // Page tree
    page_nodes: Vec<PdfPageNode>,
    current_node: Option<PdfPageNode>,

    // Text shaping cache (per document)
    shaped_cache: HashMap<String, ShapedText>,
    compiled_flow_page_programs: Arc<CompiledFlowPdfProgramCache>,
    compiled_flow_seen_glyphs: HashMap<String, Box<[u64; 1024]>>,
    pending_compiled_flow_pages: Vec<PendingCompiledFlowPage>,
    compiled_flow_shader_nanos: u64,
    compiled_flow_compression_nanos: u64,
    compiled_flow_pipeline_nanos: u64,
    compiled_flow_write_nanos: u64,
    compiled_flow_parallel_pages: usize,
    compiled_flow_worker_encoded_pages: usize,
    compiled_flow_fallback_pages: usize,
    compiled_flow_reject_shape_pages: usize,
    compiled_flow_reject_count_pages: usize,
    compiled_flow_reject_command_pages: usize,
    compiled_flow_reject_transform_pages: usize,

    // Tagged PDF state
    tag_records: Vec<TagRecord>,
    unowned_destinations: Vec<UnownedDestination>,
    page_parent_tree_keys: Vec<usize>,
    next_parent_tree_key: usize,
    active_semantic_forms: Vec<String>,
    outline: outlines::Outline,
    page_ids: Vec<usize>,
    page_content_bytes: Vec<usize>,
    page_content_stream_count: usize,
    page_content_reused_references: usize,
    content_stream_raw_bytes: usize,
    content_stream_encoded_bytes: usize,
    content_stream_compressed_count: usize,
    font_program_source_bytes: usize,
    font_program_subset_bytes: usize,
    font_program_encoded_bytes: usize,
    font_program_subset_count: usize,
    font_program_compressed_count: usize,
    font_program_subset_glyphs: usize,
    pdfvt_dpart_root_id: Option<usize>,
    pdfvt_dpart_node_id: Option<usize>,
    pdfvt_sources: Vec<(usize, crate::PdfVtDocument)>,
    pdfvt_records: Vec<crate::pdf_vt::RecordState>,
    pdfvt_documents: Vec<crate::pdf_vt::DocumentState>,
    pdfvt_page_parts: Vec<usize>,
}

/// A command-local binding for a compiled flow program. The layout document remains immutable;
/// the linker substitutes only the final painted text and x coordinate while walking it.
pub(crate) struct CompiledFlowTextOverride {
    pub(crate) command: usize,
    pub(crate) transformed: bool,
    pub(crate) x: Pt,
    pub(crate) x_pdf: Arc<str>,
    pub(crate) text: Arc<str>,
    pub(crate) shaped: Option<ShapedText>,
}

#[derive(Clone, Copy)]
enum CompiledFlowTextPlacement {
    Normal {
        y: Pt,
    },
    Transformed {
        y: Pt,
        m00: f32,
        m01: f32,
        m10: f32,
        m11: f32,
    },
}

struct CompiledFlowPaintSlot {
    command: usize,
    font_name: String,
    font_size: Pt,
    placement: CompiledFlowTextPlacement,
}

struct CompiledFlowPdfPaintSlot {
    paint: CompiledFlowPaintSlot,
    font_key: String,
    encoding: FontEncoding,
    prefix: Arc<str>,
    after_x: Arc<str>,
}

struct CompiledFlowRenderedSlot {
    start: usize,
    end: usize,
    paint: CompiledFlowPaintSlot,
}

struct CompiledFlowPageProgram {
    static_segments: Vec<Arc<str>>,
    slots: Vec<CompiledFlowPdfPaintSlot>,
    resource_fonts: Option<Arc<[Arc<str>]>>,
    capacity: usize,
}

fn compiled_flow_page_resource_fonts(commands: &[Command]) -> Option<Arc<[Arc<str>]>> {
    let mut font_name = Arc::<str>::from("Helvetica");
    let mut state_stack = Vec::<Arc<str>>::new();
    let mut fonts = Vec::<Arc<str>>::new();
    for command in commands {
        match command {
            Command::SaveState => state_stack.push(font_name.clone()),
            Command::RestoreState => {
                if let Some(saved) = state_stack.pop() {
                    font_name = saved;
                }
            }
            Command::SetFontName(name) => font_name = Arc::from(name.as_str()),
            Command::DrawString { .. } | Command::DrawStringTransformed { .. } => {
                if !fonts.iter().any(|current| current == &font_name) {
                    fonts.push(font_name.clone());
                }
            }
            Command::SetOpacity { .. }
            | Command::SetBlendMode { .. }
            | Command::ApplyBackdropFilter { .. }
            | Command::ShadingFill(_)
            | Command::DrawGlyphRun { .. }
            | Command::DrawSyntheticBoldGlyphRun { .. }
            | Command::DrawImage { .. }
            | Command::DefineForm { .. }
            | Command::DefineIsolatedForm { .. }
            | Command::DrawForm { .. }
            | Command::DrawFilteredForm { .. }
            | Command::DrawMaskedForm { .. }
            | Command::BeginOptionalContent { .. } => return None,
            _ => {}
        }
    }
    Some(fonts.into())
}

#[derive(Default)]
pub(crate) struct CompiledFlowPdfProgramCache {
    programs: RwLock<HashMap<(usize, usize), Arc<CompiledFlowPageProgram>>>,
    font_seeds: Arc<[CompiledFlowFontSeed]>,
}

struct CompiledFlowFontSeed {
    logical_name: Arc<str>,
    glyph_map: Arc<GlyphSources>,
}

impl CompiledFlowPdfProgramCache {
    fn replay_safe_clone_with_fonts(&self, font_seeds: Arc<[CompiledFlowFontSeed]>) -> Arc<Self> {
        let programs = self
            .programs
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(_, program)| program.resource_fonts.is_some())
            .map(|(key, program)| (*key, program.clone()))
            .collect();
        Arc::new(Self {
            programs: RwLock::new(programs),
            font_seeds,
        })
    }
}

impl CompiledFlowPageProgram {
    fn parallel_instantiation_rejection(
        &self,
        overrides: &[CompiledFlowTextOverride],
    ) -> Option<CompiledFlowParallelRejection> {
        if self.slots.len() != overrides.len() || self.static_segments.len() != self.slots.len() + 1
        {
            return Some(CompiledFlowParallelRejection::Count);
        }
        for (slot, bound) in self.slots.iter().zip(overrides) {
            let encoding_ready = match slot.encoding {
                FontEncoding::IdentityH => bound.shaped.is_some() || bound.text.is_empty(),
                FontEncoding::WinAnsi => true,
            };
            // Only the serial writer knows which CIDs are already assigned
            // by previous records. Keep such bindings on the linked path.
            if !encoding_ready
                || bound
                    .shaped
                    .as_ref()
                    .is_some_and(|s| s.needs_document_codes())
            {
                return Some(CompiledFlowParallelRejection::Shape);
            }
            if slot.paint.command != bound.command {
                return Some(CompiledFlowParallelRejection::Command);
            }
            if matches!(
                slot.paint.placement,
                CompiledFlowTextPlacement::Transformed { .. }
            ) != bound.transformed
            {
                return Some(CompiledFlowParallelRejection::Transform);
            }
        }
        None
    }

    fn supports_parallel_instantiation(&self, overrides: &[CompiledFlowTextOverride]) -> bool {
        self.parallel_instantiation_rejection(overrides).is_none()
    }
}

#[derive(Clone, Copy)]
enum CompiledFlowParallelRejection {
    Shape,
    Count,
    Command,
    Transform,
}

struct PendingCompiledFlowPage {
    parent_id: usize,
    content_id: usize,
    page_id: usize,
    page_index: usize,
    geometry: PageGeometry,
    content: PendingCompiledFlowContent,
}

enum PendingCompiledFlowContent {
    Ready(String),
    Program {
        program: Arc<CompiledFlowPageProgram>,
        overrides: Vec<CompiledFlowTextOverride>,
    },
    Encoded(EncodedCompiledFlowPage),
}

#[derive(Clone)]
pub(crate) struct EncodedCompiledFlowPage {
    raw_len: usize,
    data: Arc<[u8]>,
    compressed: bool,
}

fn instantiate_parallel_compiled_flow_page_program(
    program: &CompiledFlowPageProgram,
    overrides: &[CompiledFlowTextOverride],
    geometry: PageGeometry,
) -> io::Result<String> {
    if !program.supports_parallel_instantiation(overrides) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "compiled flow page bindings do not match its parallel PDF paint program",
        ));
    }

    let mut raw = String::with_capacity(program.capacity);
    for ((static_segment, slot), bound) in program
        .static_segments
        .iter()
        .zip(&program.slots)
        .zip(overrides)
    {
        raw.push_str(static_segment);
        raw.push_str(slot.prefix.as_ref());
        raw.push_str(bound.x_pdf.as_ref());
        raw.push_str(slot.after_x.as_ref());
        match slot.encoding {
            FontEncoding::IdentityH => {
                if let Some(shaped) = bound.shaped.as_ref() {
                    shaped.append_commands(&mut raw, slot.paint.font_size, None);
                } else {
                    debug_assert!(bound.text.is_empty());
                    raw.push_str("<> Tj\n");
                }
            }
            FontEncoding::WinAnsi => {
                // A cached layout can be rebound to text outside WinAnsi.
                // Encode it just like a fresh page. The record's coverage
                // report checks these final overrides, including substitutions.
                let encoded = encode_winansi_pdf_string(bound.text.as_ref());
                raw.push('(');
                raw.push_str(&encoded.text);
                raw.push_str(") Tj\n");
            }
        }
        raw.push_str("ET\n");
    }
    raw.push_str(
        program
            .static_segments
            .last()
            .expect("compiled flow page program always has a trailing segment"),
    );
    let content = wrap_page_content_for_presentation(raw, geometry);
    Ok(wrap_page_content_for_print_device_phase(
        content,
        geometry.media_size.height,
    ))
}

pub(crate) fn encode_compiled_flow_document(
    cache: &CompiledFlowPdfProgramCache,
    document: &Document,
    page_overrides: &[Vec<CompiledFlowTextOverride>],
    compress: bool,
    minimum: usize,
    compression: CompiledFlowCompression,
) -> Option<io::Result<Vec<EncodedCompiledFlowPage>>> {
    if page_overrides.len() != document.pages.len() {
        return Some(Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "compiled flow override page count does not match its display document",
        )));
    }
    let document_key = document as *const Document as usize;
    let programs = cache
        .programs
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut inputs = Vec::with_capacity(document.pages.len());
    for (source_page, (page, overrides)) in document.pages.iter().zip(page_overrides).enumerate() {
        let program = programs.get(&(document_key, source_page))?.clone();
        if !program.supports_parallel_instantiation(overrides) {
            return None;
        }
        inputs.push((program, PageGeometry::for_page(page, document.page_size)));
    }
    drop(programs);

    Some(
        inputs
            .into_iter()
            .zip(page_overrides)
            .map(|((program, geometry), overrides)| {
                let content = instantiate_parallel_compiled_flow_page_program(
                    program.as_ref(),
                    overrides,
                    geometry,
                )?;
                let raw_len = content.len();
                let compressed = compress && raw_len >= minimum;
                let data: Arc<[u8]> = if compressed {
                    flate_compress_compiled_flow(content.as_bytes(), compression).into()
                } else {
                    content.into_bytes().into()
                };
                Ok(EncodedCompiledFlowPage {
                    raw_len,
                    data,
                    compressed,
                })
            })
            .collect(),
    )
}

impl<'a, W: Write> PdfStreamWriter<'a, W> {
    pub(crate) fn new(
        writer: &'a mut W,
        page_size: Size,
        registry: Option<&'a FontRegistry>,
        options: PdfOptions,
        debug: Option<std::sync::Arc<crate::debug::DebugLogger>>,
        perf: Option<std::sync::Arc<PerfLogger>>,
    ) -> io::Result<Self> {
        let mut options = options;
        options.pdf_version = options
            .pdf_profile
            .effective_pdf_version(options.pdf_version);
        validate_profile_output_intent(&options)?;
        let mut writer = IdentityWriter::new(writer, options.pdf_profile.uses_pdfx_page_boxes());
        let mut offset: usize = 0;
        write_bytes(
            &mut writer,
            pdf_header_bytes(options.pdf_version),
            &mut offset,
        )?;
        write_bytes(&mut writer, b"%\xE2\xE3\xCF\xD3\n", &mut offset)?;
        let mut next_id = PDF_RESOURCES_ID + 1;
        let (pdfvt_dpart_root_id, pdfvt_dpart_node_id) =
            if options.pdf_profile == PdfProfile::PdfVt1 {
                let root_id = next_id;
                let node_id = next_id + 1;
                next_id += 2;
                (Some(root_id), Some(node_id))
            } else {
                (None, None)
            };

        let pdfvt_sources = options
            .pdf_vt_job
            .as_ref()
            .map(|job| {
                job.records
                    .iter()
                    .enumerate()
                    .flat_map(|(record, item)| {
                        item.documents.iter().cloned().map(move |doc| (record, doc))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let s = Self {
            writer,
            offset,
            offsets: vec![0; next_id],
            next_id,
            page_size,
            options,
            registry,
            debug,
            perf,
            fonts: BTreeMap::new(),
            next_font_resource: 1,
            type3_fonts: BTreeMap::new(),
            next_type3_resource: 1,
            current_doc_id: 0,
            current_tag_document: 0,
            current_link_document: 0,
            link_annotations: Vec::new(),
            page_link_annotations: BTreeMap::new(),
            source_link_annotations: BTreeMap::new(),
            page_source_link_annotation: BTreeMap::new(),
            doc_font_usage: BTreeMap::new(),
            image_resources: Vec::new(),
            image_name_map: HashMap::new(),
            image_crop_map: HashMap::new(),
            image_content_map: HashMap::new(),
            next_image_index: 1,
            image_bytes_total: 0,
            form_resources: Vec::new(),
            glyph_form_map: BTreeMap::new(),
            form_name_map: HashMap::new(),
            form_content_map: HashMap::new(),
            form_size_map: HashMap::new(),
            form_definition_map: HashMap::new(),
            form_isolated_map: HashMap::new(),
            masked_form_raster_cache: HashMap::new(),
            mask_coverage_raster_cache: HashMap::new(),
            mask_coverage_gs_map: HashMap::new(),
            next_form_index: 1,
            gs_resources: Vec::new(),
            gs_name_map: HashMap::new(),
            gs_blend_name_map: HashMap::new(),
            next_gs_index: 1,
            shading_resources: Vec::new(),
            shading_name_map: HashMap::new(),
            shading_alpha_gs_map: HashMap::new(),
            next_shading_index: 1,
            optional_content_names: BTreeSet::new(),
            page_nodes: Vec::new(),
            current_node: None,
            shaped_cache: HashMap::new(),
            compiled_flow_page_programs: Arc::new(CompiledFlowPdfProgramCache::default()),
            compiled_flow_seen_glyphs: HashMap::new(),
            pending_compiled_flow_pages: Vec::new(),
            compiled_flow_shader_nanos: 0,
            compiled_flow_compression_nanos: 0,
            compiled_flow_pipeline_nanos: 0,
            compiled_flow_write_nanos: 0,
            compiled_flow_parallel_pages: 0,
            compiled_flow_worker_encoded_pages: 0,
            compiled_flow_fallback_pages: 0,
            compiled_flow_reject_shape_pages: 0,
            compiled_flow_reject_count_pages: 0,
            compiled_flow_reject_command_pages: 0,
            compiled_flow_reject_transform_pages: 0,
            tag_records: Vec::new(),
            unowned_destinations: Vec::new(),
            page_parent_tree_keys: Vec::new(),
            next_parent_tree_key: 0,
            active_semantic_forms: Vec::new(),
            outline: outlines::Outline::default(),
            page_ids: Vec::new(),
            page_content_bytes: Vec::new(),
            page_content_stream_count: 0,
            page_content_reused_references: 0,
            content_stream_raw_bytes: 0,
            content_stream_encoded_bytes: 0,
            content_stream_compressed_count: 0,
            font_program_source_bytes: 0,
            font_program_subset_bytes: 0,
            font_program_encoded_bytes: 0,
            font_program_subset_count: 0,
            font_program_compressed_count: 0,
            font_program_subset_glyphs: 0,
            pdfvt_dpart_root_id,
            pdfvt_dpart_node_id,
            pdfvt_sources,
            pdfvt_records: Vec::new(),
            pdfvt_documents: Vec::new(),
            pdfvt_page_parts: Vec::new(),
        };

        Ok(s)
    }

    pub(crate) fn add_document(&mut self, doc_id: usize, document: &Document) -> io::Result<()> {
        // Guardrail: multi-doc streaming assumes a single page size.
        if (document.page_size.width - self.page_size.width).abs() > Pt::from_f32(0.01)
            || (document.page_size.height - self.page_size.height).abs() > Pt::from_f32(0.01)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mixed page sizes are not supported in a single PDF stream",
            ));
        }
        validate_profile_font_embedding(document, self.registry, &self.options)?;
        self.begin_vt_document(document.pages.len())?;
        self.current_doc_id = doc_id;
        self.current_tag_document = self.tag_records.len();
        self.shaped_cache.clear();
        self.flush_compiled_flow_pages()?;
        let links = DocumentLinks::collect(document, self.page_size, self.registry, &[])?;
        self.register_document_links(&links);
        for page in &document.pages {
            self.add_page(page)?;
        }
        Ok(())
    }

    /// Allocate annotation references before writing their page dictionaries.
    /// Internal targets are already resolved within this input document; every
    /// repeated/recipient document gets its own page-offset namespace.
    fn register_document_links(&mut self, links: &DocumentLinks) {
        let first_page = self.page_ids.len() + self.pending_compiled_flow_pages.len();
        self.current_link_document = first_page;
        // Limit headings to ordinary and explicitly tagged documents. Special
        // profiles have their own navigation and conformance requirements.
        if matches!(
            self.options.pdf_profile,
            PdfProfile::None | PdfProfile::Tagged
        ) {
            self.outline.append(links, first_page);
        }
        if matches!(
            self.options.pdf_profile,
            PdfProfile::PdfX4 | PdfProfile::PdfVt1
        ) {
            let count: usize = links.pages.iter().map(|page| page.links.len()).sum();
            if count > 0 {
                if let Some(logger) = self.debug.as_deref() {
                    logger.log_json(&format!(
                        "{{\"type\":\"pdf.links_omitted\",\"reason\":\"print_profile\",\"count\":{count}}}"
                    ));
                    logger.increment("pdf.links_omitted.print_profile", count as u64);
                }
            }
            return;
        }
        for (page, navigation) in links.pages.iter().enumerate() {
            for link in &navigation.links {
                let page_index = first_page + page;
                let destination = match &link.target {
                    Target::Local(name) => links
                        .destinations
                        .get(name)
                        .map(|(page, point)| (first_page + page, *point)),
                    Target::Uri(_) => None,
                };
                let source = (first_page, link.source_id.clone());
                // Readers that only use Rect must not activate the gaps between
                // lines, disconnected images, or axis-aligned clipped regions.
                // All pieces still belong to the same logical Link element.
                for region in link.region.annotation_regions() {
                    let object_id = self.alloc_ids(1);
                    let index = self.link_annotations.len();
                    self.link_annotations.push(PendingLinkAnnotation {
                        object_id,
                        page_index,
                        source: source.clone(),
                        link: Link {
                            region,
                            ..link.clone()
                        },
                        destination,
                        destination_structure: None,
                        struct_parent: None,
                    });
                    self.source_link_annotations
                        .entry(source.clone())
                        .or_default()
                        .push(index);
                    self.page_source_link_annotation
                        .entry((page_index, link.source_id.clone()))
                        .or_insert(index);
                    self.page_link_annotations
                        .entry(page_index)
                        .or_default()
                        .push(object_id);
                }
            }
        }
    }

    fn write_link_annotations(&mut self) -> io::Result<()> {
        for annotation in std::mem::take(&mut self.link_annotations) {
            let Some([left, bottom, right, top]) = annotation.link.region.bounds() else {
                continue;
            };
            let numbers = |values: &[f64]| {
                values
                    .iter()
                    .map(|value| format!("{value:.6}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let rect = numbers(&[left, bottom, right, top]);
            let quads = annotation
                .link
                .region
                .quads
                .iter()
                .flat_map(|quad| quad.0.iter().flat_map(|point| [point.x, point.y]))
                .collect::<Vec<_>>();
            let action = match &annotation.link.target {
                Target::Uri(uri) => format!(" /A << /S /URI /URI ({}) >>", escape_pdf_string(uri)),
                Target::Local(_) => {
                    let (page, point) = annotation.destination.ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "unresolved PDF link destination",
                        )
                    })?;
                    let page_id = self.page_ids.get(page).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "PDF link destination page is missing",
                        )
                    })?;
                    if let Some(structure_id) = annotation.destination_structure {
                        // PDF 2.0, 12.3.2.3 and Table 202: SD identifies the
                        // semantic destination; D preserves navigation in older
                        // readers that do not implement structure destinations.
                        format!(
                            " /A << /S /GoTo /D [{page_id} 0 R /XYZ {x:.6} {y:.6} null] /SD [{structure_id} 0 R /XYZ {x:.6} {y:.6} null] >>",
                            x = point.x,
                            y = point.y
                        )
                    } else {
                        format!(
                            " /Dest [{page_id} 0 R /XYZ {:.6} {:.6} null]",
                            point.x, point.y
                        )
                    }
                }
            };
            let struct_parent = annotation
                .struct_parent
                .map(|key| format!(" /StructParent {key}"))
                .unwrap_or_default();
            if self.options.pdf_profile.emits_tagged_structure()
                && annotation.struct_parent.is_none()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "authored PDF link has no structure owner",
                ));
            }
            let contents = if annotation.link.label.is_empty() {
                match &annotation.link.target {
                    Target::Uri(uri) => uri.as_str(),
                    Target::Local(name) => name.as_str(),
                }
            } else {
                &annotation.link.label
            };
            let object = format!(
                "<< /Type /Annot /Subtype /Link /P {} 0 R /Rect [{rect}] /QuadPoints [{}] /Border [0 0 0] /F 4 /Contents {}{action}{struct_parent} >>",
                self.page_ids[annotation.page_index],
                numbers(&quads),
                pdf_text_string(contents),
            );
            self.write_object(annotation.object_id, &object)?;
        }
        Ok(())
    }

    pub(crate) fn compiled_flow_program_cache(&self) -> Arc<CompiledFlowPdfProgramCache> {
        self.compiled_flow_page_programs.clone()
    }

    fn begin_vt_document(&mut self, page_count: usize) -> io::Result<()> {
        if self.options.pdf_profile != PdfProfile::PdfVt1 {
            return Ok(());
        }
        if page_count == 0 {
            return Err(crate::pdf_vt::invalid(
                "documents must contain at least one page",
            ));
        }
        let source_index = self.pdfvt_documents.len();
        let (record_index, source) = if self.pdfvt_sources.is_empty() {
            (
                source_index,
                crate::PdfVtDocument {
                    id: "document-1".to_owned(),
                    metadata: BTreeMap::new(),
                },
            )
        } else {
            self.pdfvt_sources
                .get(source_index)
                .cloned()
                .ok_or_else(|| {
                    crate::pdf_vt::invalid("more input documents than declared in pdf_vt_job")
                })?
        };
        if record_index == self.pdfvt_records.len() {
            let object_id = self.alloc_ids(1);
            let declared = self
                .options
                .pdf_vt_job
                .as_ref()
                .and_then(|job| job.records.get(record_index));
            self.pdfvt_records.push(crate::pdf_vt::RecordState {
                object_id,
                id: declared
                    .map(|record| record.id.clone())
                    .unwrap_or_else(|| format!("record-{}", record_index + 1)),
                metadata: declared
                    .map(|record| record.metadata.clone())
                    .unwrap_or_default(),
                documents: Vec::new(),
            });
        }
        let object_id = self.alloc_ids(1);
        let record = &mut self.pdfvt_records[record_index];
        record.documents.push(object_id);
        let start = self.pdfvt_page_parts.len();
        self.pdfvt_documents.push(crate::pdf_vt::DocumentState {
            object_id,
            parent_id: record.object_id,
            start,
            end: start + page_count - 1,
            source,
        });
        self.pdfvt_page_parts
            .extend(std::iter::repeat_n(object_id, page_count));
        Ok(())
    }

    pub(crate) fn compiled_flow_replay_cache(&self) -> Arc<CompiledFlowPdfProgramCache> {
        let mut fonts = self.fonts.values().collect::<Vec<_>>();
        fonts.sort_unstable_by_key(|font| font.start_id);
        let font_seeds = fonts
            .into_iter()
            .map(|font| CompiledFlowFontSeed {
                logical_name: Arc::from(font.logical_name.as_str()),
                glyph_map: Arc::new(font.glyph_map.clone()),
            })
            .collect::<Vec<_>>();
        self.compiled_flow_page_programs
            .replay_safe_clone_with_fonts(font_seeds.into())
    }

    pub(crate) fn use_compiled_flow_program_cache(
        &mut self,
        cache: Arc<CompiledFlowPdfProgramCache>,
    ) {
        self.compiled_flow_page_programs = cache;
    }

    /// Link one bound instance of an immutable compiled flow document without cloning its page
    /// command trees. Overrides must be sorted by command index within each page.
    pub(crate) fn add_compiled_flow_document(
        &mut self,
        doc_id: usize,
        document: &Document,
        page_overrides: Vec<Vec<CompiledFlowTextOverride>>,
        font_glyphs: Vec<(Arc<str>, GlyphSources)>,
        encoded_pages: Option<Vec<EncodedCompiledFlowPage>>,
    ) -> io::Result<()> {
        if page_overrides.len() != document.pages.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled flow override page count does not match its display document",
            ));
        }
        if encoded_pages
            .as_ref()
            .is_some_and(|pages| pages.len() != document.pages.len())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled flow encoded page count does not match its display document",
            ));
        }
        if (document.page_size.width - self.page_size.width).abs() > Pt::from_f32(0.01)
            || (document.page_size.height - self.page_size.height).abs() > Pt::from_f32(0.01)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mixed page sizes are not supported in a single PDF stream",
            ));
        }
        validate_profile_font_embedding(document, self.registry, &self.options)?;
        self.begin_vt_document(document.pages.len())?;
        self.current_doc_id = doc_id;
        self.current_tag_document = self.tag_records.len();
        let links =
            DocumentLinks::collect(document, self.page_size, self.registry, &page_overrides)?;
        self.register_document_links(&links);
        let document_key = document as *const Document as usize;
        let mut encoded_pages = encoded_pages.map(Vec::into_iter);
        for (source_page, (page, overrides)) in
            document.pages.iter().zip(page_overrides).enumerate()
        {
            let encoded = encoded_pages.as_mut().and_then(Iterator::next);
            self.add_page_with_compiled_flow_overrides(
                (document_key, source_page),
                page,
                overrides,
                encoded,
            )?;
        }
        if encoded_pages
            .as_mut()
            .is_some_and(|pages| pages.next().is_some())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled flow encoded page count exceeds its display document",
            ));
        }
        self.merge_compiled_flow_document_glyphs(font_glyphs)?;
        Ok(())
    }

    /// Add identical copies of one already-compiled document while writing each unique page
    /// content stream only once. Page dictionaries remain distinct and ordered, but point at the
    /// shared immutable stream and global resource dictionary.
    pub(crate) fn add_compiled_document_copies(
        &mut self,
        doc_id: usize,
        document: &Document,
        copies: usize,
    ) -> io::Result<()> {
        if copies == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled document copy count must be greater than zero",
            ));
        }
        if copies == 1 {
            return self.add_document(doc_id, document);
        }
        // Tagged content uses page-specific structure records. Keep the fully general path until
        // structure-record virtualization is implemented.
        if self.options.pdf_profile.emits_tagged_structure() {
            for copy in 0..copies {
                self.add_document(doc_id.saturating_add(copy), document)?;
            }
            return Ok(());
        }
        if (document.page_size.width - self.page_size.width).abs() > Pt::from_f32(0.01)
            || (document.page_size.height - self.page_size.height).abs() > Pt::from_f32(0.01)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mixed page sizes are not supported in a single PDF stream",
            ));
        }
        validate_profile_font_embedding(document, self.registry, &self.options)?;
        self.current_doc_id = doc_id;
        self.shaped_cache.clear();
        self.ensure_page_node();

        self.flush_compiled_flow_pages()?;
        let links = DocumentLinks::collect(document, self.page_size, self.registry, &[])?;
        let first_page_index = self.page_ids.len();
        let mut shared_contents = Vec::with_capacity(document.pages.len());
        for (source_index, page) in document.pages.iter().enumerate() {
            let content_id = self.alloc_ids(1);
            let content_stream = self.render_page(page, first_page_index + source_index)?;
            let content_len = content_stream.len();
            let geometry = PageGeometry::for_page(page, self.page_size);
            self.write_content_stream_object(content_id, "", content_stream.as_bytes())?;
            self.page_content_stream_count = self.page_content_stream_count.saturating_add(1);
            shared_contents.push((content_id, content_len, geometry));
        }

        self.page_content_reused_references = self.page_content_reused_references.saturating_add(
            document
                .pages
                .len()
                .saturating_mul(copies.saturating_sub(1)),
        );

        if let Some(usage) = self.doc_font_usage.get(&doc_id).cloned() {
            for copy in 1..copies {
                self.doc_font_usage
                    .insert(doc_id.saturating_add(copy), usage.clone());
            }
        }
        for _copy in 0..copies {
            self.begin_vt_document(document.pages.len())?;
            self.register_document_links(&links);
            for (content_id, content_len, geometry) in &shared_contents {
                self.add_page_reference_sized(*content_id, *content_len, *geometry)?;
            }
        }
        Ok(())
    }

    /// Add a columnar fixed-geometry binding batch. Static page paint is written once per source
    /// page; every output page receives only a compact, record-specific text overlay stream.
    pub(crate) fn add_compiled_document_bindings(
        &mut self,
        doc_id: usize,
        document: &Document,
        binding_plan: &CompiledBindingPlan,
        columns: &[&[String]],
        record_count: usize,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<()> {
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "compiled binding batch cancelled",
            ));
        }
        if record_count == 0
            || binding_plan.slot_lookup.is_empty()
            || columns.len() != binding_plan.slot_lookup.len()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled binding batch requires non-empty, aligned slot columns",
            ));
        }
        if columns.iter().any(|column| column.len() != record_count) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled binding columns have inconsistent row counts",
            ));
        }
        if self.options.pdf_profile.emits_tagged_structure() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled fixed-geometry bindings do not yet support tagged page structure",
            ));
        }
        if (document.page_size.width - self.page_size.width).abs() > Pt::from_f32(0.01)
            || (document.page_size.height - self.page_size.height).abs() > Pt::from_f32(0.01)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mixed page sizes are not supported in a compiled binding batch",
            ));
        }
        validate_profile_font_embedding(document, self.registry, &self.options)?;
        self.current_doc_id = doc_id;
        self.shaped_cache.clear();
        self.ensure_page_node();

        if binding_plan.pages.len() != document.pages.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled binding plan page count does not match its display document",
            ));
        }
        let mut programs = Vec::with_capacity(binding_plan.pages.len());

        for page in &binding_plan.pages {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "compiled binding batch cancelled",
                ));
            }
            let page_index = self.page_ids.len();
            let geometry = PageGeometry::for_page(&page.static_page, self.page_size);
            let static_content = self.render_page(&page.static_page, page_index)?;
            let static_content_id = self.alloc_ids(1);
            self.write_content_stream_object(static_content_id, "", static_content.as_bytes())?;
            self.page_content_stream_count = self.page_content_stream_count.saturating_add(1);

            let dynamic = if binding_overlay_uses_registered_font(&page.overlay_page, self.registry)
            {
                BindingDynamicProgram::Commands(page.overlay_page.clone())
            } else {
                let overlay_template =
                    self.render_page_sized(&page.overlay_page, page_index, geometry)?;
                let (segments, occurrences, static_bytes) =
                    compile_binding_content_segments(&overlay_template, &binding_plan.slot_lookup);
                if occurrences == page.dynamic_slot_occurrences {
                    BindingDynamicProgram::Patched {
                        segments,
                        capacity: static_bytes.saturating_add(128),
                    }
                } else {
                    BindingDynamicProgram::Commands(page.overlay_page.clone())
                }
            };
            programs.push(BindingPageProgram {
                static_content_id,
                static_content_len: static_content.len(),
                geometry,
                dynamic,
            });
        }

        let max_dynamic_capacity = programs
            .iter()
            .filter_map(|program| match &program.dynamic {
                BindingDynamicProgram::Patched { capacity, .. } => Some(*capacity),
                BindingDynamicProgram::Commands(_) => None,
            })
            .max()
            .unwrap_or(0);
        let mut dynamic_content = Vec::with_capacity(max_dynamic_capacity);
        let has_links = document
            .pages
            .iter()
            .any(|page| crate::pdf_links::has_navigation(&page.commands));
        for row in 0..record_count {
            self.begin_vt_document(document.pages.len())?;
            if has_links {
                let bound = Document {
                    page_size: document.page_size,
                    pages: document
                        .pages
                        .iter()
                        .map(|page| {
                            instantiate_binding_overlay_page(
                                page,
                                &binding_plan.slot_lookup,
                                columns,
                                row,
                            )
                        })
                        .collect(),
                };
                let links = DocumentLinks::collect(&bound, self.page_size, self.registry, &[])?;
                self.register_document_links(&links);
            }
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "compiled binding batch cancelled",
                ));
            }
            for program in &programs {
                match &program.dynamic {
                    BindingDynamicProgram::Patched { segments, .. } => {
                        instantiate_binding_content(segments, columns, row, &mut dynamic_content);
                    }
                    BindingDynamicProgram::Commands(template) => {
                        let overlay = instantiate_binding_overlay_page(
                            template,
                            &binding_plan.slot_lookup,
                            columns,
                            row,
                        );
                        dynamic_content = self
                            .render_page_sized(&overlay, self.page_ids.len(), program.geometry)?
                            .into_bytes();
                    }
                }
                self.add_bound_page(
                    program.static_content_id,
                    program.static_content_len,
                    &dynamic_content,
                    program.geometry,
                )?;
            }
        }
        Ok(())
    }

    fn add_page(&mut self, page: &Page) -> io::Result<()> {
        let page_index = self.page_ids.len();
        let geometry = PageGeometry::for_page(page, self.page_size);
        let parent_id = self.ensure_page_node();
        let start = self.alloc_ids(2);
        let content_id = start;
        let page_id = start + 1;

        if let Some(node) = self.current_node.as_mut() {
            node.kids.push(page_id);
        }

        let content_stream = self.render_page(page, page_index)?;
        self.page_content_bytes.push(content_stream.len());
        self.write_content_stream_object(content_id, "", content_stream.as_bytes())?;
        self.page_content_stream_count = self.page_content_stream_count.saturating_add(1);
        self.write_page_reference_sized(parent_id, content_id, page_id, page_index, geometry)
    }

    fn add_page_with_compiled_flow_overrides(
        &mut self,
        program_key: (usize, usize),
        page: &Page,
        overrides: Vec<CompiledFlowTextOverride>,
        encoded: Option<EncodedCompiledFlowPage>,
    ) -> io::Result<()> {
        const COMPILED_FLOW_COMPRESSION_BATCH: usize = 512;

        let page_index = self
            .page_ids
            .len()
            .saturating_add(self.pending_compiled_flow_pages.len());
        let geometry = PageGeometry::for_page(page, self.page_size);
        let parent_id = self.ensure_page_node();
        let start = self.alloc_ids(2);
        let content_id = start;
        let page_id = start + 1;

        if let Some(node) = self.current_node.as_mut() {
            node.kids.push(page_id);
        }

        let shader_started = Timer::now();
        let cached_program = if !self.options.pdf_profile.emits_tagged_structure() {
            self.compiled_flow_page_programs
                .programs
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&program_key)
                .cloned()
        } else {
            None
        };
        if encoded.is_some() || cached_program.is_some() {
            if let Some(fonts) = cached_program
                .as_ref()
                .and_then(|program| program.resource_fonts.as_deref())
            {
                for font_name in fonts {
                    self.ensure_font(font_name.as_ref())?;
                }
            }
        }
        let content = if let Some(encoded) = encoded {
            self.compiled_flow_parallel_pages = self.compiled_flow_parallel_pages.saturating_add(1);
            self.compiled_flow_worker_encoded_pages =
                self.compiled_flow_worker_encoded_pages.saturating_add(1);
            PendingCompiledFlowContent::Encoded(encoded)
        } else if self.options.pdf_profile.emits_tagged_structure() {
            PendingCompiledFlowContent::Ready(self.render_page_sized_with_compiled_flow_overrides(
                page, page_index, geometry, &overrides,
            )?)
        } else if let Some(program) = cached_program {
            if let Some(rejection) = program.parallel_instantiation_rejection(&overrides) {
                match rejection {
                    CompiledFlowParallelRejection::Shape => {
                        self.compiled_flow_reject_shape_pages =
                            self.compiled_flow_reject_shape_pages.saturating_add(1);
                    }
                    CompiledFlowParallelRejection::Count => {
                        self.compiled_flow_reject_count_pages =
                            self.compiled_flow_reject_count_pages.saturating_add(1);
                    }
                    CompiledFlowParallelRejection::Command => {
                        self.compiled_flow_reject_command_pages =
                            self.compiled_flow_reject_command_pages.saturating_add(1);
                    }
                    CompiledFlowParallelRejection::Transform => {
                        self.compiled_flow_reject_transform_pages =
                            self.compiled_flow_reject_transform_pages.saturating_add(1);
                    }
                }
                self.compiled_flow_fallback_pages =
                    self.compiled_flow_fallback_pages.saturating_add(1);
                PendingCompiledFlowContent::Ready(self.instantiate_compiled_flow_page_program(
                    program.as_ref(),
                    &overrides,
                    geometry,
                )?)
            } else {
                self.compiled_flow_parallel_pages =
                    self.compiled_flow_parallel_pages.saturating_add(1);
                PendingCompiledFlowContent::Program { program, overrides }
            }
        } else {
            let (content, program) =
                self.compile_flow_page_program(page, page_index, geometry, &overrides)?;
            self.compiled_flow_page_programs
                .programs
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(program_key, Arc::new(program));
            PendingCompiledFlowContent::Ready(content)
        };
        self.compiled_flow_shader_nanos = self
            .compiled_flow_shader_nanos
            .saturating_add(u64::try_from(shader_started.elapsed().as_nanos()).unwrap_or(u64::MAX));
        self.pending_compiled_flow_pages
            .push(PendingCompiledFlowPage {
                parent_id,
                content_id,
                page_id,
                page_index,
                geometry,
                content,
            });
        if self.pending_compiled_flow_pages.len() >= COMPILED_FLOW_COMPRESSION_BATCH {
            self.flush_compiled_flow_pages()?;
        }
        Ok(())
    }

    fn flush_compiled_flow_pages(&mut self) -> io::Result<()> {
        if self.pending_compiled_flow_pages.is_empty() {
            return Ok(());
        }
        let pending = std::mem::take(&mut self.pending_compiled_flow_pages);
        let compress = self.options.compress_content_streams;
        let minimum = self.options.compress_content_stream_min_bytes;
        let compression = self.options.compiled_flow_compression;
        let encode = |content: &str| {
            let raw_len = content.len();
            let compressed = compress && raw_len >= minimum;
            let data: Arc<[u8]> = if compressed {
                flate_compress_compiled_flow(content.as_bytes(), compression).into()
            } else {
                Arc::from(content.as_bytes())
            };
            EncodedCompiledFlowPage {
                raw_len,
                data,
                compressed,
            }
        };
        let pipeline_started = Timer::now();
        let encoded = if pending
            .iter()
            .all(|page| matches!(page.content, PendingCompiledFlowContent::Encoded(_)))
        {
            pending
                .iter()
                .map(|page| match &page.content {
                    PendingCompiledFlowContent::Encoded(encoded) => Ok(encoded.clone()),
                    _ => unreachable!("all compiled flow pages were encoded"),
                })
                .collect()
        } else {
            crate::parallel::map_ordered(&pending, |page| match &page.content {
                PendingCompiledFlowContent::Encoded(encoded) => Ok(encoded.clone()),
                PendingCompiledFlowContent::Ready(content) => Ok(encode(content)),
                PendingCompiledFlowContent::Program { program, overrides } => {
                    instantiate_parallel_compiled_flow_page_program(
                        program.as_ref(),
                        overrides,
                        page.geometry,
                    )
                    .map(|content| encode(&content))
                }
            })
        };
        self.compiled_flow_pipeline_nanos = self.compiled_flow_pipeline_nanos.saturating_add(
            u64::try_from(pipeline_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
        );
        let encoded = encoded.into_iter().collect::<io::Result<Vec<_>>>()?;

        let write_started = Timer::now();
        for (page, encoded) in pending.into_iter().zip(encoded) {
            self.content_stream_raw_bytes = self
                .content_stream_raw_bytes
                .saturating_add(encoded.raw_len);
            self.content_stream_encoded_bytes = self
                .content_stream_encoded_bytes
                .saturating_add(encoded.data.len());
            let dictionary = if encoded.compressed {
                self.content_stream_compressed_count =
                    self.content_stream_compressed_count.saturating_add(1);
                "/Filter /FlateDecode"
            } else {
                ""
            };
            self.write_stream_object_bytes(page.content_id, dictionary, &encoded.data)?;
            self.page_content_bytes.push(encoded.raw_len);
            self.page_content_stream_count = self.page_content_stream_count.saturating_add(1);
            self.write_page_reference_sized(
                page.parent_id,
                page.content_id,
                page.page_id,
                page.page_index,
                page.geometry,
            )?;
        }
        self.compiled_flow_write_nanos = self
            .compiled_flow_write_nanos
            .saturating_add(u64::try_from(write_started.elapsed().as_nanos()).unwrap_or(u64::MAX));
        Ok(())
    }

    fn add_page_reference_sized(
        &mut self,
        content_id: usize,
        content_len: usize,
        geometry: PageGeometry,
    ) -> io::Result<()> {
        let page_index = self.page_ids.len();
        let parent_id = self.ensure_page_node();
        let page_id = self.alloc_ids(1);
        if let Some(node) = self.current_node.as_mut() {
            node.kids.push(page_id);
        }
        self.page_content_bytes.push(content_len);
        self.write_page_reference_sized(parent_id, content_id, page_id, page_index, geometry)
    }

    fn add_bound_page(
        &mut self,
        static_content_id: usize,
        static_content_len: usize,
        dynamic_content: &[u8],
        geometry: PageGeometry,
    ) -> io::Result<()> {
        let page_index = self.page_ids.len();
        let parent_id = self.ensure_page_node();
        let start = self.alloc_ids(2);
        let dynamic_content_id = start;
        let page_id = start + 1;
        if let Some(node) = self.current_node.as_mut() {
            node.kids.push(page_id);
        }
        self.page_content_bytes
            .push(static_content_len.saturating_add(dynamic_content.len()));
        self.write_uncompressed_content_stream_object(dynamic_content_id, "", dynamic_content)?;
        self.page_content_stream_count = self.page_content_stream_count.saturating_add(1);
        let contents = format!("[{} 0 R {} 0 R]", static_content_id, dynamic_content_id);
        self.write_page_reference_contents_sized(
            parent_id, &contents, page_id, page_index, geometry,
        )
    }

    fn write_page_reference_sized(
        &mut self,
        parent_id: usize,
        content_id: usize,
        page_id: usize,
        page_index: usize,
        geometry: PageGeometry,
    ) -> io::Result<()> {
        self.write_page_reference_contents_sized(
            parent_id,
            &format!("{} 0 R", content_id),
            page_id,
            page_index,
            geometry,
        )
    }

    fn write_page_reference_contents_sized(
        &mut self,
        parent_id: usize,
        contents: &str,
        page_id: usize,
        page_index: usize,
        geometry: PageGeometry,
    ) -> io::Result<()> {
        self.page_ids.push(page_id);

        let (struct_parents, tabs) = if self.options.pdf_profile.emits_tagged_structure() {
            (
                format!(" /StructParents {}", self.page_parent_tree_key(page_index)),
                " /Tabs /S",
            )
        } else {
            (String::new(), "")
        };
        let page_boxes = page_box_entries(self.options.pdf_profile, geometry);
        let dpart = self
            .pdfvt_page_parts
            .get(page_index)
            .map(|id| format!(" /DPart {} 0 R", id))
            .unwrap_or_default();
        let annotations = self
            .page_link_annotations
            .get(&page_index)
            .map(|ids| {
                format!(
                    " /Annots [{}]",
                    ids.iter()
                        .map(|id| format!("{id} 0 R"))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            })
            .unwrap_or_default();
        let page_obj = format!(
            "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 {} {}]{} /Resources {} 0 R /Contents {}{}{}{}{annotations} >>",
            parent_id,
            fmt_pt(geometry.media_size.width),
            fmt_pt(geometry.media_size.height),
            page_boxes,
            PDF_RESOURCES_ID,
            contents,
            dpart,
            struct_parents,
            tabs
        );
        self.write_object(page_id, &page_obj)
    }

    pub(crate) fn finish(&mut self) -> io::Result<usize> {
        let t_finish = Timer::now();
        self.flush_compiled_flow_pages()?;
        if let Some(node) = self.current_node.take() {
            self.page_nodes.push(node);
        }

        // 1) Fonts (some objects were allocated early but not written yet).
        let fonts = std::mem::take(&mut self.fonts);
        let type3_fonts = std::mem::take(&mut self.type3_fonts);
        let doc_font_usage = std::mem::take(&mut self.doc_font_usage);

        if let Some(logger) = self.debug.as_deref() {
            let mut glyph_counts: BTreeMap<String, usize> = BTreeMap::new();
            for (key, font_state) in &fonts {
                glyph_counts.insert(key.clone(), font_state.glyph_map.len());
            }

            let mut doc_map: BTreeMap<usize, Vec<(String, usize)>> = BTreeMap::new();
            for (doc_id, names) in doc_font_usage {
                let mut rows: Vec<(String, usize)> = Vec::new();
                for name in names {
                    let key = normalize_font_key(&name);
                    let glyphs = glyph_counts.get(&key).copied().unwrap_or(0);
                    rows.push((name, glyphs));
                }
                rows.sort_by(|a, b| a.0.cmp(&b.0));
                doc_map.insert(doc_id, rows);
            }

            let mut out = String::from("{\"type\":\"jit.fonts\",\"docs\":[");
            let mut first_doc = true;
            for (doc_id, fonts) in doc_map {
                if !first_doc {
                    out.push(',');
                }
                first_doc = false;
                out.push_str(&format!("{{\"doc_id\":{},\"fonts\":[", doc_id));
                let mut first_font = true;
                for (name, glyphs) in fonts {
                    if !first_font {
                        out.push(',');
                    }
                    first_font = false;
                    out.push_str(&format!(
                        "{{\"name\":\"{}\",\"glyphs\":{}}}",
                        json_escape(&name),
                        glyphs
                    ));
                }
                out.push_str("]}");
            }
            out.push_str("]}");
            logger.log_json(&out);
        }

        if let Some(registry) = self.registry {
            for (_name, font_state) in &fonts {
                match font_state.kind {
                    StreamFontKind::Type1 => {
                        self.write_object(
                            font_state.start_id,
                            &font_object(&font_state.logical_name),
                        )?;
                    }
                    StreamFontKind::TrueTypeWinAnsi => {
                        let Some(font) = registry.resolve(&font_state.logical_name) else {
                            return Err(io::Error::new(
                                io::ErrorKind::NotFound,
                                format!("font not found in registry: {}", font_state.logical_name),
                            ));
                        };
                        let font_file_id = font_state.start_id;
                        let descriptor_id = font_state.start_id + 1;
                        let font_id = font_state.start_id + 2;
                        let used_gids: BTreeSet<u16> = font
                            .metrics
                            .glyph_ids
                            .iter()
                            .copied()
                            .filter(|glyph| *glyph != 0)
                            .collect();
                        let subset = registry.cached_truetype_subset(&font.name, &used_gids);
                        let base_name =
                            subset_font_name(font, subset.as_ref().map(|value| &value.tag));
                        let program = subset
                            .as_ref()
                            .map(|value| value.data.as_slice())
                            .unwrap_or(font.data.as_slice());
                        self.write_font_file_stream_object(
                            font_file_id,
                            program,
                            subset
                                .as_ref()
                                .and_then(|value| value.compressed.as_deref()),
                            font.program_kind,
                            font.data.len(),
                            subset.as_ref().map(|value| value.glyph_count),
                        )?;
                        self.write_object(
                            descriptor_id,
                            &font_descriptor_object(font, font_file_id, &base_name),
                        )?;
                        self.write_object(
                            font_id,
                            &truetype_font_object(font, descriptor_id, &base_name),
                        )?;
                    }
                    StreamFontKind::TrueTypeIdentityH => {
                        let Some(font) = registry.resolve(&font_state.logical_name) else {
                            return Err(io::Error::new(
                                io::ErrorKind::NotFound,
                                format!("font not found in registry: {}", font_state.logical_name),
                            ));
                        };
                        let font_file_id = font_state.start_id;
                        let descriptor_id = font_state.start_id + 1;
                        let cid_font_id = font_state.start_id + 2;
                        let to_unicode_id = font_state.start_id + 3;
                        let type0_font_id = font_state.start_id + 4;

                        let mut glyph_map = font_state.glyph_map.resolved();
                        if glyph_map.is_empty() {
                            let gid = registry.map_glyph_id_for_char(&font.name, ' ');
                            if gid != 0 {
                                glyph_map.insert(gid, " ".to_string());
                            }
                        }
                        let used_gids: BTreeSet<u16> = glyph_map.keys().copied().collect();
                        // Painted subsets are specific to this writer. Sharing
                        // them with another job could discard required layers.
                        let truetype_subset = if let Some(forms) = &font_state.color {
                            if forms.painted(&used_gids) {
                                crate::font_subset::subset_painted_color(&font.data, &used_gids)
                                    .map(crate::font::CachedTrueTypeSubset::encode)
                            } else {
                                None
                            }
                        } else {
                            registry.cached_truetype_subset(&font.name, &used_gids)
                        };
                        let cff_subset = registry.cached_cff_subset(&font.name, &used_gids);
                        let subset_tag = truetype_subset
                            .as_ref()
                            .map(|value| &value.tag)
                            .or_else(|| cff_subset.as_ref().map(|value| &value.tag));
                        let base_name = subset_font_name(font, subset_tag);
                        let program = truetype_subset
                            .as_ref()
                            .map(|value| value.data.as_slice())
                            .or_else(|| cff_subset.as_ref().map(|value| value.pdf_data.as_slice()))
                            .unwrap_or(font.data.as_slice());
                        let compressed = truetype_subset
                            .as_ref()
                            .and_then(|value| value.compressed.as_deref())
                            .or_else(|| {
                                cff_subset
                                    .as_ref()
                                    .and_then(|value| value.compressed.as_deref())
                            });
                        let full_color = (font_state.color.is_some() && subset_tag.is_none())
                            .then(|| crate::flate_native::zlib_deflate_parallel(program));
                        let compressed = compressed.or(full_color.as_deref());
                        let subset_glyph_count = truetype_subset
                            .as_ref()
                            .map(|value| value.glyph_count)
                            .or_else(|| cff_subset.as_ref().map(|value| value.glyph_count));
                        let mut descriptor = font_descriptor_object(font, font_file_id, &base_name);
                        if subset_tag.is_some()
                            && matches!(
                                self.options.pdf_profile,
                                PdfProfile::PdfA1a | PdfProfile::PdfA1b
                            )
                        {
                            // TrueType subsets preserve the original glyph namespace
                            // (unused slots have empty outlines); CFF subsets use dense CIDs.
                            let cid_count = if let Some(subset) = cff_subset.as_ref() {
                                subset.glyph_count
                            } else {
                                SfntFace::parse(program, 0)
                                    .map(|face| {
                                        usize::from(face.number_of_glyphs())
                                            + font_state.glyph_map.aliases.len()
                                    })
                                    .unwrap_or(0)
                            };
                            if cid_count == 0 {
                                return Err(io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "PDF/A-1 subset font has no readable CID namespace",
                                ));
                            }
                            let mut cid_set = vec![0xff; cid_count.div_ceil(8)];
                            if cid_count % 8 != 0 {
                                *cid_set.last_mut().unwrap() = 0xff << (8 - cid_count % 8);
                            }
                            let cid_set_id = self.alloc_ids(1);
                            self.write_stream_object_bytes(cid_set_id, "", &cid_set)?;
                            descriptor.insert_str(
                                descriptor.len() - 2,
                                &format!("/CIDSet {cid_set_id} 0 R "),
                            );
                        }
                        self.write_font_file_stream_object(
                            font_file_id,
                            program,
                            compressed,
                            font.program_kind,
                            font.data.len(),
                            subset_glyph_count,
                        )?;
                        self.write_object(descriptor_id, &descriptor)?;

                        let mut w_entries: Vec<String> = Vec::new();
                        for gid in &used_gids {
                            let width = format_fixed(cid_glyph_width(registry, font, *gid), 5);
                            let cid = cff_subset
                                .as_ref()
                                .and_then(|subset| subset.old_to_new.get(gid))
                                .copied()
                                .unwrap_or(*gid);
                            w_entries.push(format!("{} [{}]", cid, width));
                        }
                        // Character widths and ToUnicode use CIDs. The
                        // embedded program above only needs the original GIDs.
                        let mut aliases = font_state.glyph_map.aliases.iter().collect::<Vec<_>>();
                        aliases.sort_unstable_by_key(|&(_, &cid)| cid);
                        for (&(gid, ref value), &cid) in aliases {
                            let width = format_fixed(cid_glyph_width(registry, font, gid), 5);
                            w_entries.push(format!("{} [{}]", cid, width));
                            glyph_map.insert(cid, value.clone());
                        }
                        let w_array = if w_entries.is_empty() {
                            String::new()
                        } else {
                            format!("/W [{}]", w_entries.join(" "))
                        };
                        let (cid_subtype, cid_to_gid_map, encoding) = match font.program_kind {
                            FontProgramKind::OpenTypeCff => {
                                let encoding = if let Some(subset) = cff_subset.as_ref() {
                                    let encoding_id = self.alloc_ids(1);
                                    let cmap = cid_encoding_cmap(&subset.old_to_new);
                                    self.write_stream_object_bytes(
                                        encoding_id,
                                        "",
                                        cmap.as_bytes(),
                                    )?;
                                    format!("{} 0 R", encoding_id)
                                } else {
                                    "/Identity-H".to_string()
                                };
                                ("CIDFontType0", String::new(), encoding)
                            }
                            FontProgramKind::TrueType => {
                                let mapping = if let Some(raw) = font_state.glyph_map.cid_to_gid() {
                                    let map_id = self.alloc_ids(1);
                                    self.write_stream_object_bytes(
                                        map_id,
                                        "/Filter /FlateDecode",
                                        &flate_compress(&raw),
                                    )?;
                                    format!("/CIDToGIDMap {map_id} 0 R")
                                } else {
                                    "/CIDToGIDMap /Identity".to_owned()
                                };
                                ("CIDFontType2", mapping, "/Identity-H".to_string())
                            }
                        };
                        self.write_object(
                            cid_font_id,
                            &format!(
                                "<< /Type /Font /Subtype /{} /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R {} {} >>",
                                cid_subtype,
                                base_name,
                                descriptor_id,
                                w_array,
                                cid_to_gid_map,
                            ),
                        )?;

                        let to_unicode = to_unicode_cmap(&glyph_map);
                        self.write_stream_object_bytes(to_unicode_id, "", to_unicode.as_bytes())?;
                        self.write_object(
                            type0_font_id,
                            &format!(
                                "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding {} /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
                                base_name,
                                encoding,
                                cid_font_id,
                                to_unicode_id
                            ),
                        )?;
                    }
                }
            }
        } else {
            // No registry: still emit basic Type1 font objects.
            for (_name, font_state) in &fonts {
                if font_state.kind == StreamFontKind::Type1 {
                    self.write_object(font_state.start_id, &font_object(&font_state.logical_name))?;
                }
            }
        }

        if let Some(registry) = self.registry {
            for type3_font in type3_fonts.values() {
                let glyph_map = fonts
                    .get(&normalize_font_key(&type3_font.logical_name))
                    .map(|font| &font.glyph_map.direct);
                self.write_type3_font(type3_font, registry, glyph_map)?;
            }
        }

        let optional_content_names = std::mem::take(&mut self.optional_content_names);
        let mut optional_content_entries: Vec<(String, usize)> = Vec::new();
        for name in optional_content_names {
            let obj_id = self.alloc_ids(1);
            self.write_object(obj_id, &optional_content_group_object(&name))?;
            optional_content_entries.push((name, obj_id));
        }

        // 2) Resources dictionary (referenced by every page).
        let mut font_entries: Vec<(String, usize)> = Vec::new();
        for (_name, font_state) in &fonts {
            font_entries.push((font_state.resource.clone(), font_state.font_object_id()));
        }
        for font_state in type3_fonts.values() {
            font_entries.push((font_state.resource.clone(), font_state.font_id));
        }
        let mut resources = vec![format!("/Font {}", font_resources(&font_entries))];
        let mut xobjects: Vec<(String, usize)> = Vec::new();
        xobjects.extend(self.image_resources.iter().cloned());
        xobjects.extend(self.form_resources.iter().cloned());
        if !xobjects.is_empty() {
            resources.push(format!("/XObject {}", xobject_resources(&xobjects)));
        }
        if !self.gs_resources.is_empty() {
            resources.push(format!(
                "/ExtGState {}",
                extgstate_resources(&self.gs_resources)
            ));
        }
        if !self.shading_resources.is_empty() {
            resources.push(format!(
                "/Shading {}",
                shading_resources(&self.shading_resources)
            ));
        }
        if !optional_content_entries.is_empty() {
            resources.push(format!(
                "/Properties {}",
                optional_content_resources(&optional_content_entries)
            ));
        }
        self.write_object(PDF_RESOURCES_ID, &format!("<< {} >>", resources.join(" ")))?;

        // 3) Page tree nodes + root.
        let page_nodes = std::mem::take(&mut self.page_nodes);
        for node in &page_nodes {
            self.write_object(
                node.id,
                &format!(
                    "<< /Type /Pages /Parent {} 0 R /Count {} /Kids [{}] >>",
                    PDF_PAGES_ID,
                    node.kids.len(),
                    node.kids
                        .iter()
                        .map(|id| format!("{} 0 R", id))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            )?;
        }

        let total_pages: usize = page_nodes.iter().map(|n| n.kids.len()).sum();
        let kids = page_nodes
            .iter()
            .map(|n| format!("{} 0 R", n.id))
            .collect::<Vec<_>>()
            .join(" ");
        self.write_object(
            PDF_PAGES_ID,
            &format!("<< /Type /Pages /Count {} /Kids [{}] >>", total_pages, kids),
        )?;

        // 4) Tagged PDF structure (optional).
        let mut struct_tree_root_id: Option<usize> = None;
        if self.options.pdf_profile.emits_tagged_structure() {
            let uses_pdf20_structure_namespace =
                self.options.pdf_profile.uses_pdf20_structure_namespace();
            attach_unowned_destinations(
                &mut self.tag_records,
                std::mem::take(&mut self.unowned_destinations),
            );
            let tag_records = normalize_shared_structure(normalize_definition_list_structure(
                table_structure::normalize(normalize_figure_structure(std::mem::take(
                    &mut self.tag_records,
                ))),
            ));
            let tag_count = tag_records.len();
            if let Some(debug) = &self.debug {
                for tag in &tag_records {
                    if let Some(node) = &tag.table_semantics {
                        for issue in &node.header_issues {
                            debug.log_json(&format!("{{\"type\":\"pdf.table_header_issue\",\"document\":{},\"table\":{},\"cell\":{},\"code\":\"{}\"}}", tag.table_document, node.table_key, node.cell_key.map(|key| key.to_string()).unwrap_or_else(|| "null".into()), crate::debug::json_escape(issue)));
                        }
                    }
                }
            }
            let extra_pdf20_structure_objects = if uses_pdf20_structure_namespace { 2 } else { 0 };
            let start_id = self.alloc_ids(tag_count + 2 + extra_pdf20_structure_objects);
            let parent_tree_id = start_id + tag_count;
            let root_id = start_id + tag_count + 1;
            let document_node_id =
                uses_pdf20_structure_namespace.then_some(start_id + tag_count + 2);
            let namespace_id = uses_pdf20_structure_namespace.then_some(start_id + tag_count + 3);
            let ids = tag_records
                .iter()
                .enumerate()
                .filter_map(|(index, tag)| {
                    tag.structure_id
                        .as_ref()
                        .map(|id| (id.clone(), start_id + index))
                })
                .collect::<BTreeMap<_, _>>();
            let id_tree_id = (!ids.is_empty()).then(|| self.alloc_ids(1));

            if uses_pdf20_structure_namespace {
                let mut destinations = BTreeMap::new();
                for (index, tag) in tag_records.iter().enumerate() {
                    for source in &tag.destination_sources {
                        destinations
                            .entry(source.clone())
                            .or_insert(start_id + index);
                    }
                }
                for annotation in &mut self.link_annotations {
                    if let Target::Local(name) = &annotation.link.target {
                        annotation.destination_structure = Some(
                            *destinations
                                .get(&(annotation.source.0, name.clone()))
                                .ok_or_else(|| {
                                    io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!("PDF/UA-2 link destination {name:?} has no tagged content"),
                            )
                                })?,
                        );
                    }
                }
            }

            let mut children: Vec<Vec<usize>> = vec![Vec::new(); tag_count];
            for (idx, tag) in tag_records.iter().enumerate() {
                if let Some(parent) = tag.parent {
                    if let Some(list) = children.get_mut(parent) {
                        list.push(idx);
                    }
                }
            }
            let mut stream_parent_tree: Vec<Vec<Option<usize>>> =
                vec![Vec::new(); self.next_parent_tree_key];
            let mut root_kids: Vec<usize> = Vec::new();
            for (i, tag) in tag_records.iter().enumerate() {
                if let Some(page_id) = self.page_ids.get(tag.page_index).copied() {
                    let id = start_id + i;
                    let role = escape_pdf_name(&tag.role);
                    let parent_id = tag
                        .parent
                        .map(|p| start_id + p)
                        .or(document_node_id)
                        .unwrap_or(root_id);
                    let mut k_parts: Vec<String> = Vec::new();
                    if let Some(mcid) = tag.mcid {
                        k_parts.push(match tag.content_stream {
                            TagContentStream::Page => format!("{mcid}"),
                            TagContentStream::Form { object_id, .. } => format!(
                                "<< /Type /MCR /Stm {object_id} 0 R /Pg {page_id} 0 R /MCID {mcid} >>"
                            ),
                        });
                    }
                    if let Some(kids) = children.get(i) {
                        for child in kids {
                            k_parts.push(format!("{} 0 R", start_id + *child));
                        }
                    }
                    if let Some(source) = &tag.link_source {
                        if let Some(indices) = self.source_link_annotations.get(source) {
                            for &annotation_index in indices {
                                let annotation = &mut self.link_annotations[annotation_index];
                                annotation.struct_parent =
                                    Some(self.next_parent_tree_key + annotation_index);
                                k_parts.push(format!(
                                    "<< /Type /OBJR /Obj {} 0 R /Pg {} 0 R >>",
                                    annotation.object_id, self.page_ids[annotation.page_index]
                                ));
                            }
                        }
                    }
                    let k_entry = if k_parts.is_empty() {
                        "[]".to_string()
                    } else if k_parts.len() == 1 {
                        k_parts[0].clone()
                    } else {
                        format!("[{}]", k_parts.join(" "))
                    };
                    let mut obj = format!(
                        "<< /Type /StructElem /S /{} /P {} 0 R /Pg {} 0 R /K {}",
                        role, parent_id, page_id, k_entry
                    );
                    if let Some(alt) = tag.alt.as_deref() {
                        if tag.link_source.is_some() {
                            obj.push_str(&format!(" /Alt {}", pdf_text_string(alt)));
                        } else {
                            obj.push_str(&format!(" /Alt ({})", escape_pdf_string(alt)));
                        }
                    }
                    if let Some(actual_text) = tag.actual_text.as_deref() {
                        obj.push_str(&format!(" /ActualText {}", pdf_text_string(actual_text)));
                    }
                    if let Some(attributes) = table_attributes(tag) {
                        obj.push_str(&attributes);
                    }
                    if let Some(attributes) = list_attributes(tag, uses_pdf20_structure_namespace) {
                        obj.push_str(&attributes);
                    }
                    if let Some(structure_id) = &tag.structure_id {
                        obj.push_str(&format!(" /ID ({structure_id})"));
                    }
                    obj.push_str(" >>");
                    self.write_object(id, &obj)?;
                    if tag.parent.is_none() {
                        root_kids.push(id);
                    }
                    let stream_key = match tag.content_stream {
                        TagContentStream::Page => self.page_parent_tree_keys[tag.page_index],
                        TagContentStream::Form {
                            parent_tree_key, ..
                        } => parent_tree_key,
                    };
                    if let (Some(list), Some(mcid)) =
                        (stream_parent_tree.get_mut(stream_key), tag.mcid)
                    {
                        let mcid = mcid as usize;
                        if list.len() <= mcid {
                            list.resize(mcid + 1, None);
                        }
                        list[mcid] = Some(id);
                    }
                }
            }

            let mut nums_entries: Vec<String> = Vec::new();
            for (idx, elems) in stream_parent_tree.iter().enumerate() {
                let refs = elems
                    .iter()
                    .map(|id| {
                        id.map(|v| format!("{} 0 R", v))
                            .unwrap_or_else(|| "null".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                nums_entries.push(format!("{} [{}]", idx, refs));
            }
            let link_owners = tag_records
                .iter()
                .enumerate()
                .filter_map(|(index, tag)| {
                    tag.link_source
                        .as_ref()
                        .map(|source| (source, start_id + index))
                })
                .collect::<BTreeMap<_, _>>();
            for annotation in &self.link_annotations {
                if let (Some(key), Some(owner)) = (
                    annotation.struct_parent,
                    link_owners.get(&annotation.source),
                ) {
                    nums_entries.push(format!("{key} {owner} 0 R"));
                }
            }
            let parent_tree_obj = format!("<< /Nums [{}] >>", nums_entries.join(" "));
            self.write_object(parent_tree_id, &parent_tree_obj)?;

            let kids = root_kids
                .iter()
                .map(|id| format!("{} 0 R", id))
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(namespace_id) = namespace_id {
                self.write_object(
                    namespace_id,
                    "<< /Type /Namespace /NS (http://iso.org/pdf2/ssn) >>",
                )?;
            }
            if let (Some(document_node_id), Some(namespace_id)) = (document_node_id, namespace_id) {
                let document_obj = format!(
                    "<< /Type /StructElem /S /Document /P {} 0 R /NS {} 0 R /K [{}] >>",
                    root_id, namespace_id, kids
                );
                self.write_object(document_node_id, &document_obj)?;
            }
            let root_k_entry = document_node_id
                .map(|id| format!("[{} 0 R]", id))
                .unwrap_or_else(|| format!("[{}]", kids));
            let id_tree_entry = if let Some(id_tree_id) = id_tree_id {
                self.write_structure_id_tree(id_tree_id, &ids)?;
                format!(" /IDTree {id_tree_id} 0 R")
            } else {
                String::new()
            };
            let root_obj = format!(
                "<< /Type /StructTreeRoot /K {} /ParentTree {} 0 R{id_tree_entry} >>",
                root_k_entry, parent_tree_id
            );
            self.write_object(root_id, &root_obj)?;
            struct_tree_root_id = Some(root_id);
        }

        self.write_link_annotations()?;

        let mut pdfvt_dpart_root_id: Option<usize> = None;
        if let (Some(root_id), Some(job_id)) = (self.pdfvt_dpart_root_id, self.pdfvt_dpart_node_id)
        {
            if self.page_ids.is_empty() || self.pdfvt_page_parts.len() != self.page_ids.len() {
                return Err(crate::pdf_vt::invalid(
                    "DPart page coverage does not match the rendered job",
                ));
            }
            if !self.pdfvt_sources.is_empty()
                && self.pdfvt_documents.len() != self.pdfvt_sources.len()
            {
                return Err(crate::pdf_vt::invalid(
                    "fewer input documents than declared in pdf_vt_job",
                ));
            }
            let documents = std::mem::take(&mut self.pdfvt_documents);
            for part in documents {
                let end = if part.end == part.start {
                    String::new()
                } else {
                    format!(" /End {} 0 R", self.page_ids[part.end])
                };
                self.write_object(
                    part.object_id,
                    &format!(
                        "<< /Type /DPart /Parent {} 0 R /Start {} 0 R{}{} >>",
                        part.parent_id,
                        self.page_ids[part.start],
                        end,
                        crate::pdf_vt::dpm(&part.source.id, &part.source.metadata)
                    ),
                )?;
            }
            let records = std::mem::take(&mut self.pdfvt_records);
            let record_refs = records
                .iter()
                .map(|r| format!("{} 0 R", r.object_id))
                .collect::<Vec<_>>()
                .join(" ");
            for record in records {
                let children = record
                    .documents
                    .iter()
                    .map(|id| format!("{id} 0 R"))
                    .collect::<Vec<_>>()
                    .join(" ");
                self.write_object(
                    record.object_id,
                    &format!(
                        "<< /Type /DPart /Parent {job_id} 0 R /DParts [{children}]{} >>",
                        crate::pdf_vt::dpm(&record.id, &record.metadata)
                    ),
                )?;
            }
            let default_job = crate::PdfVtJob {
                id: "job".to_owned(),
                ..Default::default()
            };
            let job = self.options.pdf_vt_job.as_ref().unwrap_or(&default_job);
            let job_metadata = crate::pdf_vt::dpm(&job.id, &job.metadata);
            self.write_object(
                job_id,
                &format!(
                    "<< /Type /DPart /Parent {root_id} 0 R /DParts [{record_refs}]{job_metadata} >>"
                ),
            )?;
            self.write_object(root_id, &format!("<< /Type /DPartRoot /DPartRootNode {job_id} 0 R /NodeNameList [/Job /Record /Document] /RecordLevel 1 >>"))?;
            pdfvt_dpart_root_id = Some(root_id);
        }

        // 5) Compliance objects + Catalog.
        let mut metadata_id: Option<usize> = None;
        let mut output_intent_id: Option<usize> = None;
        let mut info_id: Option<usize> = None;
        let mut embedded_files_names_id: Option<usize> = None;
        let mut embedded_file_spec_id: Option<usize> = None;
        let pdf_profile = self.options.pdf_profile;
        let doc_lang = self.options.document_lang.clone();
        let doc_title = self.options.document_title.clone();
        let output_intent = self.options.output_intent.clone();
        let timestamp = self
            .options
            .document_timestamp
            .clone()
            .unwrap_or_else(|| "1970-01-01T00:00:00Z".parse().unwrap());
        let identity = self.writer.identity(
            timestamp.clone(),
            &[
                pdf_profile.as_str().as_bytes(),
                doc_lang.as_deref().unwrap_or("").as_bytes(),
                doc_title.as_deref().unwrap_or("").as_bytes(),
                output_intent
                    .as_ref()
                    .map_or(&[][..], |oi| oi.icc_profile.as_slice()),
                output_intent
                    .as_ref()
                    .map_or("", |oi| oi.identifier.as_str())
                    .as_bytes(),
                output_intent
                    .as_ref()
                    .and_then(|oi| oi.info.as_deref())
                    .unwrap_or("")
                    .as_bytes(),
            ],
        );
        if pdf_profile != PdfProfile::None {
            if let Some(xmp) = build_xmp_metadata(
                pdf_profile,
                self.options.pdf_version,
                doc_lang.as_deref(),
                doc_title.as_deref(),
                &timestamp,
                identity.as_ref(),
            ) {
                let id = self.alloc_ids(1);
                self.write_object(id, &metadata_stream_object(&xmp))?;
                metadata_id = Some(id);
            }
            if let Some(oi) = output_intent.as_ref() {
                let icc_id = self.alloc_ids(1);
                self.write_icc_profile_stream_object(icc_id, &oi.icc_profile, oi.n_components)?;
                let oi_id = self.alloc_ids(1);
                self.write_object(oi_id, &output_intent_object(oi, icc_id, pdf_profile))?;
                output_intent_id = Some(oi_id);
            }
            if pdf_profile == PdfProfile::PdfA4f {
                let embedded_file_id = self.alloc_ids(1);
                self.write_object(embedded_file_id, &pdfa4f_seed_embedded_file_stream_object())?;
                let file_spec_id = self.alloc_ids(1);
                self.write_object(
                    file_spec_id,
                    &pdfa4f_seed_file_spec_object(embedded_file_id),
                )?;
                let names_id = self.alloc_ids(1);
                self.write_object(names_id, &pdfa4f_seed_names_object(file_spec_id))?;
                embedded_files_names_id = Some(names_id);
                embedded_file_spec_id = Some(file_spec_id);
            }
        }

        let mut catalog = format!("<< /Type /Catalog /Pages {} 0 R", PDF_PAGES_ID);
        if let Some(root) = self.write_outline()? {
            catalog.push_str(&format!(" /Outlines {root} 0 R"));
        }
        if let Some(lang) = doc_lang.as_deref() {
            catalog.push_str(&format!(" /Lang ({})", escape_pdf_string(lang)));
        }
        if doc_title.is_some() {
            catalog.push_str(" /ViewerPreferences << /DisplayDocTitle true >>");
        }
        if (doc_title.is_some() && !pdf_profile.is_pdfa4_family())
            || matches!(pdf_profile, PdfProfile::PdfX4 | PdfProfile::PdfVt1)
        {
            let id = self.alloc_ids(1);
            self.write_object(
                id,
                &info_object(doc_title.as_deref(), pdf_profile, identity.as_ref()),
            )?;
            info_id = Some(id);
        }
        if let Some(id) = metadata_id {
            catalog.push_str(&format!(" /Metadata {} 0 R", id));
        }
        if let Some(id) = output_intent_id {
            catalog.push_str(&format!(" /OutputIntents [{} 0 R]", id));
        }
        if let Some(id) = pdfvt_dpart_root_id {
            catalog.push_str(&format!(" /DPartRoot {} 0 R", id));
        }
        if let Some(id) = embedded_files_names_id {
            catalog.push_str(&format!(" /Names << /EmbeddedFiles {} 0 R >>", id));
        }
        if let Some(id) = embedded_file_spec_id {
            catalog.push_str(&format!(" /AF [{} 0 R]", id));
        }
        if !optional_content_entries.is_empty() {
            let ocg_ids = optional_content_entries
                .iter()
                .map(|(_, id)| *id)
                .collect::<Vec<_>>();
            catalog.push_str(&format!(" /OCProperties {}", ocproperties_dict(&ocg_ids)));
        }
        if let Some(id) = struct_tree_root_id {
            catalog.push_str(&format!(
                " /StructTreeRoot {} 0 R /MarkInfo << /Marked true >>",
                id
            ));
        }
        catalog.push_str(" >>");
        self.write_object(PDF_CATALOG_ID, &catalog)?;

        // 6) XRef + trailer.
        let total_objects = self.next_id.saturating_sub(1);
        let xref_start = self.offset;
        write_str(
            &mut self.writer,
            &format!("xref\n0 {}\n", total_objects + 1),
            &mut self.offset,
        )?;
        write_bytes(&mut self.writer, b"0000000000 65535 f \n", &mut self.offset)?;
        for id in 1..=total_objects {
            let obj_offset = self.offsets.get(id).copied().unwrap_or(0);
            write_str(
                &mut self.writer,
                &format!("{:010} 00000 n \n", obj_offset),
                &mut self.offset,
            )?;
        }
        let mut trailer = format!(
            "trailer\n<< /Size {} /Root {} 0 R",
            total_objects + 1,
            PDF_CATALOG_ID
        );
        if let Some(id) = info_id {
            trailer.push_str(&format!(" /Info {} 0 R", id));
        }
        if pdf_profile != PdfProfile::None {
            let file_id = identity
                .as_ref()
                .map(|identity| identity.file_id.clone())
                .unwrap_or_else(|| {
                    deterministic_file_id(
                        pdf_profile,
                        self.options.pdf_version,
                        doc_lang.as_deref(),
                        doc_title.as_deref(),
                        self.page_ids.len(),
                        total_objects,
                        xref_start,
                    )
                });
            trailer.push_str(&format!(" /ID [<{}> <{}>]", file_id, file_id));
        }
        trailer.push_str(&format!(" >>\nstartxref\n{}\n%%EOF", xref_start));
        write_str(&mut self.writer, &trailer, &mut self.offset)?;

        let bytes_written = self.offset;
        let content_ratio_ppm = if self.content_stream_raw_bytes == 0 {
            1_000_000u64
        } else {
            ((self.content_stream_encoded_bytes as u128)
                .saturating_mul(1_000_000)
                .saturating_div(self.content_stream_raw_bytes as u128)) as u64
        };
        let finish_ms = t_finish.elapsed().as_secs_f64() * 1000.0;
        if let Some(logger) = self.debug.as_deref() {
            let json = format!(
                "{{\"type\":\"jit.link\",\"ms\":{:.3},\"bytes\":{},\"pages\":{},\"fonts\":{},\"images\":{},\"forms\":{},\"shadings\":{},\"extgstates\":{},\"image_bytes\":{},\"content_stream_raw_bytes\":{},\"content_stream_encoded_bytes\":{},\"content_stream_compressed\":{},\"content_stream_ratio_ppm\":{},\"page_content_streams\":{},\"page_content_reused_references\":{},\"font_program_source_bytes\":{},\"font_program_subset_bytes\":{},\"font_program_encoded_bytes\":{},\"font_program_subsets\":{},\"font_program_compressed\":{},\"font_program_subset_glyphs\":{}}}",
                finish_ms,
                bytes_written,
                self.page_ids.len(),
                fonts.len(),
                self.image_resources.len(),
                self.form_resources.len(),
                self.shading_resources.len(),
                self.gs_resources.len(),
                self.image_bytes_total,
                self.content_stream_raw_bytes,
                self.content_stream_encoded_bytes,
                self.content_stream_compressed_count,
                content_ratio_ppm,
                self.page_content_stream_count,
                self.page_content_reused_references,
                self.font_program_source_bytes,
                self.font_program_subset_bytes,
                self.font_program_encoded_bytes,
                self.font_program_subset_count,
                self.font_program_compressed_count,
                self.font_program_subset_glyphs,
            );
            logger.log_json(&json);
            let profile_json = format!(
                "{{\"type\":\"jit.pdf_profile\",\"pdf_version\":\"{}\",\"pdf_profile\":\"{}\",\"metadata\":{},\"output_intent\":{},\"tagged_structure\":{},\"struct_tree_root\":{},\"page_boxes\":{},\"pdfvt_dpart_root\":{},\"embedded_files\":{},\"pdf_declaration\":{},\"requires_output_intent\":{},\"requires_embedded_fonts\":{}}}",
                match self.options.pdf_version {
                    PdfVersion::Pdf16 => "1.6",
                    PdfVersion::Pdf17 => "1.7",
                    PdfVersion::Pdf20 => "2.0",
                },
                self.options.pdf_profile.as_str(),
                metadata_id.is_some(),
                output_intent_id.is_some(),
                self.options.pdf_profile.emits_tagged_structure(),
                struct_tree_root_id.is_some(),
                self.options.pdf_profile.uses_pdfx_page_boxes(),
                pdfvt_dpart_root_id.is_some(),
                embedded_files_names_id.is_some(),
                matches!(
                    self.options.pdf_profile,
                    PdfProfile::Wtpdf1r | PdfProfile::Wtpdf1a
                ),
                self.options.pdf_profile.requires_output_intent(),
                self.options.pdf_profile.requires_embedded_fonts(),
            );
            logger.log_json(&profile_json);
        }
        if let Some(perf_logger) = self.perf.as_deref() {
            perf_logger.log_span_ms("pdf.link", None, finish_ms);
            perf_logger.log_span_ms(
                "compile.flow.pdf_shader",
                None,
                self.compiled_flow_shader_nanos as f64 / 1_000_000.0,
            );
            perf_logger.log_span_ms(
                "compile.flow.compress",
                None,
                self.compiled_flow_compression_nanos as f64 / 1_000_000.0,
            );
            perf_logger.log_span_ms(
                "compile.flow.pipeline",
                None,
                self.compiled_flow_pipeline_nanos as f64 / 1_000_000.0,
            );
            perf_logger.log_span_ms(
                "compile.flow.write",
                None,
                self.compiled_flow_write_nanos as f64 / 1_000_000.0,
            );
            perf_logger.log_counts(
                "pdf.link",
                None,
                &[
                    ("bytes", bytes_written as u64),
                    ("pages", self.page_ids.len() as u64),
                    ("fonts", fonts.len() as u64),
                    ("images", self.image_resources.len() as u64),
                    ("forms", self.form_resources.len() as u64),
                    ("shadings", self.shading_resources.len() as u64),
                    ("extgstates", self.gs_resources.len() as u64),
                    ("image_bytes", self.image_bytes_total as u64),
                    (
                        "content_stream_raw_bytes",
                        self.content_stream_raw_bytes as u64,
                    ),
                    (
                        "content_stream_encoded_bytes",
                        self.content_stream_encoded_bytes as u64,
                    ),
                    (
                        "content_stream_compressed",
                        self.content_stream_compressed_count as u64,
                    ),
                    ("content_stream_ratio_ppm", content_ratio_ppm),
                    (
                        "page_content_streams",
                        self.page_content_stream_count as u64,
                    ),
                    (
                        "page_content_reused_references",
                        self.page_content_reused_references as u64,
                    ),
                    (
                        "compiled_flow_parallel_pages",
                        self.compiled_flow_parallel_pages as u64,
                    ),
                    (
                        "compiled_flow_worker_encoded_pages",
                        self.compiled_flow_worker_encoded_pages as u64,
                    ),
                    (
                        "compiled_flow_fallback_pages",
                        self.compiled_flow_fallback_pages as u64,
                    ),
                    (
                        "compiled_flow_reject_shape_pages",
                        self.compiled_flow_reject_shape_pages as u64,
                    ),
                    (
                        "compiled_flow_reject_count_pages",
                        self.compiled_flow_reject_count_pages as u64,
                    ),
                    (
                        "compiled_flow_reject_command_pages",
                        self.compiled_flow_reject_command_pages as u64,
                    ),
                    (
                        "compiled_flow_reject_transform_pages",
                        self.compiled_flow_reject_transform_pages as u64,
                    ),
                    (
                        "font_program_source_bytes",
                        self.font_program_source_bytes as u64,
                    ),
                    (
                        "font_program_subset_bytes",
                        self.font_program_subset_bytes as u64,
                    ),
                    (
                        "font_program_encoded_bytes",
                        self.font_program_encoded_bytes as u64,
                    ),
                    (
                        "font_program_subsets",
                        self.font_program_subset_count as u64,
                    ),
                    (
                        "font_program_compressed",
                        self.font_program_compressed_count as u64,
                    ),
                    (
                        "font_program_subset_glyphs",
                        self.font_program_subset_glyphs as u64,
                    ),
                    (
                        "profile_metadata",
                        if metadata_id.is_some() { 1 } else { 0 },
                    ),
                    (
                        "profile_output_intent",
                        if output_intent_id.is_some() { 1 } else { 0 },
                    ),
                    (
                        "profile_tagged_structure",
                        if struct_tree_root_id.is_some() { 1 } else { 0 },
                    ),
                    (
                        "profile_pdfvt_dpart_root",
                        if pdfvt_dpart_root_id.is_some() { 1 } else { 0 },
                    ),
                    (
                        "profile_embedded_files",
                        if embedded_files_names_id.is_some() {
                            1
                        } else {
                            0
                        },
                    ),
                ],
            );
        }
        Ok(bytes_written)
    }

    fn append_text_paint(
        &mut self,
        out: &mut String,
        font_name: &str,
        font_size: Pt,
        page_height: Pt,
        placement: CompiledFlowTextPlacement,
        x: Pt,
        text: &str,
        pre_shaped: Option<&ShapedText>,
        paint_layers: bool,
    ) -> io::Result<bool> {
        let font_key = self.font_key(font_name);
        // Resolve only fonts used by text, and record usage in each document
        // even when the shared font resource was created by an earlier one.
        self.ensure_font(font_name)?;
        let Some((resource, encoding)) = self
            .fonts
            .get(&font_key)
            .map(|font| (font.resource.clone(), font.encoding))
        else {
            return Ok(false);
        };

        out.push_str("BT\n");
        out.push_str(&format!("/{} {} Tf\n", resource, fmt_pt(font_size)));
        match placement {
            CompiledFlowTextPlacement::Normal { y } => {
                out.push_str(&format!(
                    "{} {} Td\n",
                    fmt_pt(x),
                    fmt_pt(page_height - y - font_size)
                ));
            }
            CompiledFlowTextPlacement::Transformed {
                y,
                m00,
                m01,
                m10,
                m11,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {} {} Tm\n",
                    fmt(m00),
                    fmt(m01),
                    fmt(m10),
                    fmt(m11),
                    fmt_pt(x),
                    fmt_pt(y)
                ));
            }
        }

        match encoding {
            FontEncoding::WinAnsi => {
                let encoded = encode_winansi_pdf_string(text);
                if encoded.replaced > 0 {
                    if let Some(logger) = self.debug.as_deref() {
                        let json = format!(
                            "{{\"type\":\"pdf.winansi.lossy\",\"font\":{},\"replaced\":{},\"sample\":{}}}",
                            json_escape(font_name),
                            encoded.replaced,
                            json_escape(&truncate_preview(text, 80))
                        );
                        logger.log_json(&json);
                        logger.increment("pdf.winansi.lossy", encoded.replaced as u64);
                    }
                }
                if encoded.fallbacks > 0 {
                    if let Some(logger) = self.debug.as_deref() {
                        let json = format!(
                            "{{\"type\":\"pdf.winansi.fallback\",\"font\":{},\"fallbacks\":{},\"sample\":{}}}",
                            json_escape(font_name),
                            encoded.fallbacks,
                            json_escape(&truncate_preview(text, 80))
                        );
                        logger.log_json(&json);
                        logger.increment("pdf.winansi.fallback", encoded.fallbacks as u64);
                        if matches!(placement, CompiledFlowTextPlacement::Normal { .. }) {
                            let known_loss = format!(
                                "{{\"type\":\"jit.known_loss\",\"code\":\"FONT_FALLBACK_USED\",\"font\":{},\"fallbacks\":{},\"sample\":{}}}",
                                json_escape(font_name),
                                encoded.fallbacks,
                                json_escape(&truncate_preview(text, 80))
                            );
                            logger.log_json(&known_loss);
                            logger.increment(
                                "jit.known_loss.font_fallback_used",
                                encoded.fallbacks as u64,
                            );
                        }
                    }
                }
                out.push_str(&format!("({}) Tj\n", encoded.text));
            }
            FontEncoding::IdentityH => {
                if let Some(shaped) = pre_shaped {
                    let sources = self.fonts.get_mut(&font_key).map(|font| {
                        font.glyph_map.include(shaped);
                        &mut font.glyph_map
                    });
                    shaped.append_commands(out, font_size, sources);
                } else if let Some((shaped, sources)) =
                    self.cached_text_shape(&font_key, font_size, text)
                {
                    shaped.append_commands(out, font_size, Some(sources));
                } else {
                    let hex = self.encode_cid_hex_fallback(&font_key, font_name, text);
                    out.push_str(&format!("{} Tj\n", hex));
                }
            }
        }
        out.push_str("ET\n");
        if paint_layers
            && self
                .fonts
                .get(&font_key)
                .is_some_and(|font| font.color.is_some())
        {
            self.paint_color_text(
                out,
                &font_key,
                font_name,
                text,
                font_size,
                x,
                page_height,
                placement,
            )?;
        }
        Ok(true)
    }

    fn render_page(&mut self, page: &Page, page_index: usize) -> io::Result<String> {
        let geometry = PageGeometry::for_page(page, self.page_size);
        self.render_page_sized(page, page_index, geometry)
    }

    fn render_page_sized(
        &mut self,
        page: &Page,
        page_index: usize,
        geometry: PageGeometry,
    ) -> io::Result<String> {
        let content = self.render_commands(
            &page.commands,
            geometry.logical_size.height,
            Some(page_index),
        )?;
        let content = wrap_page_content_for_presentation(content, geometry);
        Ok(wrap_page_content_for_print_device_phase(
            content,
            geometry.media_size.height,
        ))
    }

    fn render_page_sized_with_compiled_flow_overrides(
        &mut self,
        page: &Page,
        page_index: usize,
        geometry: PageGeometry,
        overrides: &[CompiledFlowTextOverride],
    ) -> io::Result<String> {
        let content = self.render_commands_with_filter_offset(
            &page.commands,
            geometry.logical_size.height,
            Some(page_index),
            None,
            overrides,
            None,
            None,
        )?;
        let content = wrap_page_content_for_presentation(content, geometry);
        Ok(wrap_page_content_for_print_device_phase(
            content,
            geometry.media_size.height,
        ))
    }

    fn compile_flow_page_program(
        &mut self,
        page: &Page,
        page_index: usize,
        geometry: PageGeometry,
        overrides: &[CompiledFlowTextOverride],
    ) -> io::Result<(String, CompiledFlowPageProgram)> {
        let mut rendered_slots = Vec::with_capacity(overrides.len());
        let raw = self.render_commands_with_filter_offset(
            &page.commands,
            geometry.logical_size.height,
            Some(page_index),
            None,
            overrides,
            Some(&mut rendered_slots),
            None,
        )?;
        if rendered_slots.len() != overrides.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "compiled flow page did not render every bound text slot",
            ));
        }

        let mut static_segments = Vec::with_capacity(rendered_slots.len() + 1);
        let mut slots = Vec::with_capacity(rendered_slots.len());
        let mut cursor = 0usize;
        for (rendered, bound) in rendered_slots.into_iter().zip(overrides) {
            if rendered.start < cursor
                || rendered.end < rendered.start
                || rendered.end > raw.len()
                || rendered.paint.command != bound.command
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "compiled flow page produced invalid text slot boundaries",
                ));
            }
            static_segments.push(Arc::from(&raw[cursor..rendered.start]));
            slots.push(
                self.compile_flow_pdf_paint_slot(rendered.paint, geometry.logical_size.height)?,
            );
            cursor = rendered.end;
        }
        static_segments.push(Arc::from(&raw[cursor..]));
        let program = CompiledFlowPageProgram {
            static_segments,
            slots,
            // Replaying only font resources cannot restore color form IDs.
            resource_fonts: compiled_flow_page_resource_fonts(&page.commands).filter(|fonts| {
                !fonts.iter().any(|name| {
                    self.fonts
                        .get(&self.font_key(name))
                        .is_some_and(|f| f.color.is_some())
                })
            }),
            capacity: raw.len().saturating_add(256),
        };
        let content = wrap_page_content_for_presentation(raw, geometry);
        let content = wrap_page_content_for_print_device_phase(content, geometry.media_size.height);
        Ok((content, program))
    }

    fn compile_flow_pdf_paint_slot(
        &mut self,
        paint: CompiledFlowPaintSlot,
        page_height: Pt,
    ) -> io::Result<CompiledFlowPdfPaintSlot> {
        let font_key = self.font_key(&paint.font_name);
        if !self.fonts.contains_key(&font_key) {
            self.ensure_font(&paint.font_name)?;
        }
        let Some((resource, encoding)) = self
            .fonts
            .get(&font_key)
            .map(|font| (font.resource.clone(), font.encoding))
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "compiled flow text slot font could not be linked",
            ));
        };

        let mut prefix = String::with_capacity(64);
        prefix.push_str("BT\n/");
        prefix.push_str(&resource);
        prefix.push(' ');
        prefix.push_str(&fmt_pt(paint.font_size));
        prefix.push_str(" Tf\n");
        let after_x = match paint.placement {
            CompiledFlowTextPlacement::Normal { y } => {
                format!(" {} Td\n", fmt_pt(page_height - y - paint.font_size))
            }
            CompiledFlowTextPlacement::Transformed {
                y,
                m00,
                m01,
                m10,
                m11,
            } => {
                prefix.push_str(&fmt(m00));
                prefix.push(' ');
                prefix.push_str(&fmt(m01));
                prefix.push(' ');
                prefix.push_str(&fmt(m10));
                prefix.push(' ');
                prefix.push_str(&fmt(m11));
                prefix.push(' ');
                format!(" {} Tm\n", fmt_pt(y))
            }
        };
        Ok(CompiledFlowPdfPaintSlot {
            paint,
            font_key,
            encoding,
            prefix: Arc::from(prefix),
            after_x: Arc::from(after_x),
        })
    }

    fn merge_compiled_flow_document_glyphs(
        &mut self,
        font_glyphs: Vec<(Arc<str>, GlyphSources)>,
    ) -> io::Result<()> {
        for (font_name, glyphs) in font_glyphs {
            let font_key = self.font_key(font_name.as_ref());
            let Some(font_state) = self.fonts.get_mut(&font_key) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "compiled flow text slot font could not be linked",
                ));
            };
            let seen = self
                .compiled_flow_seen_glyphs
                .entry(font_key)
                .or_insert_with(|| Box::new([0; 1024]));
            font_state.glyph_map.add_components(&glyphs.components);
            for (gid, value) in glyphs.direct {
                let word = usize::from(gid) >> 6;
                let mask = 1_u64 << (u32::from(gid) & 63);
                if seen[word] & mask == 0 {
                    font_state.glyph_map.direct.entry(gid).or_insert(value);
                    seen[word] |= mask;
                }
            }
        }
        Ok(())
    }

    fn instantiate_compiled_flow_page_program(
        &mut self,
        program: &CompiledFlowPageProgram,
        overrides: &[CompiledFlowTextOverride],
        geometry: PageGeometry,
    ) -> io::Result<String> {
        if program.slots.len() != overrides.len()
            || program.static_segments.len() != program.slots.len() + 1
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled flow page bindings do not match its PDF paint program",
            ));
        }
        let mut raw = String::with_capacity(program.capacity);
        for ((static_segment, slot), bound) in program
            .static_segments
            .iter()
            .zip(&program.slots)
            .zip(overrides)
        {
            let transformed = matches!(
                slot.paint.placement,
                CompiledFlowTextPlacement::Transformed { .. }
            );
            if slot.paint.command != bound.command || transformed != bound.transformed {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "compiled flow text binding targets a different PDF paint slot",
                ));
            }
            raw.push_str(static_segment);
            if slot.encoding == FontEncoding::IdentityH {
                if let Some(shaped) = bound.shaped.as_ref() {
                    let Some(font_state) = self.fonts.get_mut(&slot.font_key) else {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "compiled flow text slot font could not be linked",
                        ));
                    };
                    font_state.glyph_map.include(shaped);
                    raw.push_str(slot.prefix.as_ref());
                    raw.push_str(bound.x_pdf.as_ref());
                    raw.push_str(slot.after_x.as_ref());
                    shaped.append_commands(
                        &mut raw,
                        slot.paint.font_size,
                        Some(&mut font_state.glyph_map),
                    );
                    raw.push_str("ET\n");
                    continue;
                }
            }
            if !self.append_text_paint(
                &mut raw,
                &slot.paint.font_name,
                slot.paint.font_size,
                geometry.logical_size.height,
                slot.paint.placement,
                bound.x,
                bound.text.as_ref(),
                bound.shaped.as_ref(),
                false,
            )? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "compiled flow text slot font could not be linked",
                ));
            }
        }
        raw.push_str(
            program
                .static_segments
                .last()
                .expect("compiled flow page program always has a trailing segment"),
        );
        let content = wrap_page_content_for_presentation(raw, geometry);
        Ok(wrap_page_content_for_print_device_phase(
            content,
            geometry.media_size.height,
        ))
    }

    fn render_commands(
        &mut self,
        commands: &[Command],
        page_height: Pt,
        page_index: Option<usize>,
    ) -> io::Result<String> {
        self.render_commands_with_filter_offset(
            commands,
            page_height,
            page_index,
            None,
            &[],
            None,
            None,
        )
    }

    fn render_commands_with_filter_offset(
        &mut self,
        commands: &[Command],
        page_height: Pt,
        page_index: Option<usize>,
        filter_raster_offset: Option<(Pt, Pt)>,
        compiled_flow_overrides: &[CompiledFlowTextOverride],
        mut compiled_flow_capture: Option<&mut Vec<CompiledFlowRenderedSlot>>,
        form_context: Option<FormTagContext>,
    ) -> io::Result<String> {
        let mut out = String::new();
        let mut current_font_size = Pt::from_f32(12.0);
        let mut current_font_name = "Helvetica".to_string();
        let mut current_fill = Color::BLACK;
        let mut current_text_rendering_mode = 0u8;
        let mut graphics_state_stack: Vec<(Pt, String, Color, u8)> = Vec::new();
        let mut emitted_paired_text = false;
        let mut resume_at = 0;
        let page_text = page_index.is_some() || crate::canvas::is_page_text_layer(commands);
        let mut tag_stack: Vec<usize> = Vec::new();
        let mut link_scope_stack: Vec<(usize, usize)> = Vec::new();
        let content_stream = form_context
            .as_ref()
            .map(|context| context.content_stream)
            .unwrap_or_default();
        let inherited_parent = form_context.as_ref().and_then(|context| context.parent);
        let group_scope = form_context
            .as_ref()
            .and_then(|context| context.group_scope);
        let mut needs_document_destination = form_context.is_none();
        let mut pending_destinations: Vec<Option<(usize, String)>> = form_context
            .map(|context| context.destinations.into_iter().map(Some).collect())
            .unwrap_or_default();
        let mut untagged_formula = UntaggedFormula::default();
        let mut next_form_mcid = 0u32;
        let mut suppressed_tag_depth = 0usize;
        let mut marked_content_stack: Vec<bool> = Vec::new();
        let mut explicit_artifact_depth = 0usize;
        let mut automatic_artifact_open = false;
        let tag_enabled = self.options.pdf_profile.emits_tagged_structure() && page_index.is_some();
        if tag_enabled && matches!(content_stream, TagContentStream::Page) {
            self.page_parent_tree_key(page_index.unwrap());
        }

        if compiled_flow_overrides
            .windows(2)
            .any(|pair| pair[0].command >= pair[1].command)
            || compiled_flow_overrides
                .last()
                .is_some_and(|value| value.command >= commands.len())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "compiled flow text overrides are not strictly command-sorted",
            ));
        }
        let mut next_override = 0usize;
        for (command_index, cmd) in commands.iter().enumerate() {
            if command_index < resume_at {
                continue;
            }
            let compiled_flow_override = compiled_flow_overrides
                .get(next_override)
                .filter(|value| value.command == command_index);
            if compiled_flow_override.is_some() {
                next_override += 1;
            }
            if let Some(value) = compiled_flow_override {
                let valid_target = matches!(
                    (value.transformed, cmd),
                    (false, Command::DrawString { .. })
                        | (true, Command::DrawStringTransformed { .. })
                );
                if !valid_target {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "compiled flow override does not target its expected text command",
                    ));
                }
            }
            if !tag_enabled {
                untagged_formula.observe(cmd, &mut out);
            }
            let semantic_form =
                if tag_enabled && explicit_artifact_depth == 0 && suppressed_tag_depth == 0 {
                    match cmd {
                        Command::DrawForm { resource_id, .. }
                        | Command::DrawMaskedForm { resource_id, .. } => {
                            self.form_has_semantic_content(resource_id)?
                        }
                        _ => false,
                    }
                } else {
                    false
                };
            let marked_content_boundary = matches!(
                cmd,
                Command::BeginTag { .. }
                    | Command::BeginTagActualText { .. }
                    | Command::EndTag
                    | Command::BeginArtifact { .. }
                    | Command::BeginOptionalContent { .. }
                    | Command::EndMarkedContent
            );
            if automatic_artifact_open
                && (marked_content_boundary || command_paints_text_content(cmd) || semantic_form)
            {
                out.push_str("EMC\n");
                automatic_artifact_open = false;
            }
            if tag_enabled
                && !automatic_artifact_open
                // A grouping tag (BMC without an MCID) establishes hierarchy,
                // but cannot classify painted content. An enclosing MCID can
                // still cover a grouping child, for example inside a Figure.
                && tag_stack
                    .iter()
                    .all(|&index| self.tag_records[index].mcid.is_none())
                && explicit_artifact_depth == 0
                && command_paints_nontext_content(cmd)
                && !semantic_form
            {
                out.push_str("/Artifact BMC\n");
                automatic_artifact_open = true;
            }
            match cmd {
                Command::SaveState => {
                    graphics_state_stack.push((
                        current_font_size,
                        current_font_name.clone(),
                        current_fill,
                        current_text_rendering_mode,
                    ));
                    out.push_str("q\n");
                }
                Command::RestoreState => {
                    if let Some((font_size, font_name, fill, text_mode)) =
                        graphics_state_stack.pop()
                    {
                        current_font_size = font_size;
                        current_font_name = font_name;
                        current_fill = fill;
                        current_text_rendering_mode = text_mode;
                    }
                    out.push_str("Q\n");
                }
                Command::Translate(x, y) => {
                    // Canvas transform translations use CSS's top-down axis;
                    // PDF's user space is bottom-up.
                    out.push_str(&format!("1 0 0 1 {} {} cm\n", fmt_pt(*x), fmt_pt(-*y)));
                }
                Command::CssTransformOrigin { x, y, inverse } => {
                    let pdf_y = page_height - *y;
                    let (tx, ty) = if *inverse { (-*x, -pdf_y) } else { (*x, pdf_y) };
                    out.push_str(&format!("1 0 0 1 {} {} cm\n", fmt_pt(tx), fmt_pt(ty)));
                }
                Command::Scale(x, y) => {
                    out.push_str(&format!("{} 0 0 {} 0 0 cm\n", fmt(*x), fmt(*y)));
                }
                Command::Rotate(angle) => {
                    // Canvas uses CSS/SVG's top-down axis. Conjugate the
                    // rotation into PDF's bottom-up user space.
                    let (sin, cos) = crate::math::sin_cos(-*angle);
                    out.push_str(&format!(
                        "{} {} {} {} 0 0 cm\n",
                        fmt(cos),
                        fmt(sin),
                        fmt(-sin),
                        fmt(cos)
                    ));
                }
                Command::ConcatMatrix { a, b, c, d, e, f } => {
                    // F * M * F converts a top-down affine matrix into PDF's
                    // bottom-up user space (F flips the y axis).
                    out.push_str(&format!(
                        "{} {} {} {} {} {} cm\n",
                        fmt(*a),
                        fmt(-*b),
                        fmt(-*c),
                        fmt(*d),
                        fmt_pt(*e),
                        fmt_pt(-*f)
                    ));
                }
                Command::Meta { key, value } => {
                    if tag_enabled
                        && explicit_artifact_depth == 0
                        && suppressed_tag_depth == 0
                        && key == crate::inline_opacity::GROUP_SOURCE
                    {
                        if let Some(record) = tag_stack
                            .last()
                            .and_then(|index| self.tag_records.get_mut(*index))
                        {
                            if record.mcid.is_none() {
                                record.group_source =
                                    Some((page_index.unwrap(), group_scope, value.clone()));
                            }
                        }
                    }
                    if tag_enabled {
                        if key == crate::canvas::META_DIAGNOSTIC_SCOPE_BEGIN_KEY {
                            link_scope_stack.push((tag_stack.len(), pending_destinations.len()));
                        } else if key == crate::canvas::META_DIAGNOSTIC_SCOPE_END_KEY {
                            if let Some((depth, destinations)) = link_scope_stack.pop() {
                                tag_stack.truncate(depth);
                                let unowned = pending_destinations
                                    .drain(destinations..)
                                    .flatten()
                                    .collect();
                                self.retain_destination_context(
                                    unowned,
                                    tag_stack.last().copied().or(inherited_parent),
                                    page_index.unwrap_or(0),
                                );
                            }
                        } else if key == crate::link_semantics::META_DESTINATION
                            && explicit_artifact_depth == 0
                            && suppressed_tag_depth == 0
                        {
                            pending_destinations
                                .push(Some((self.current_link_document, value.clone())));
                        } else if key == crate::link_semantics::META_LINK_ID
                            && explicit_artifact_depth == 0
                            && suppressed_tag_depth == 0
                        {
                            let source = (self.current_link_document, value.clone());
                            if let Some(annotation) = self
                                .page_source_link_annotation
                                .get(&(page_index.unwrap_or(0), value.clone()))
                                .map(|&index| &self.link_annotations[index])
                            {
                                let index = self.tag_records.len();
                                self.tag_records.push(TagRecord {
                                    page_index: page_index.unwrap_or(0),
                                    content_stream,
                                    mcid: None,
                                    role: "Link".into(),
                                    alt: (!annotation.link.label.is_empty())
                                        .then(|| annotation.link.label.clone()),
                                    actual_text: None,
                                    scope: None,
                                    parent: tag_stack.last().copied().or(inherited_parent),
                                    column_span: None,
                                    row_span: None,
                                    table_semantics: None,
                                    table_document: self.current_tag_document,
                                    structure_id: None,
                                    list_numbering: None,
                                    html_figure_group: false,
                                    link_source: Some(source),
                                    group_source: None,
                                    destination_sources: take_structure_destinations(
                                        &mut pending_destinations,
                                        &mut needs_document_destination,
                                        self.current_link_document,
                                    ),
                                });
                                tag_stack.push(index);
                            }
                        }
                    }
                    if tag_enabled
                        && explicit_artifact_depth == 0
                        && suppressed_tag_depth == 0
                        && key == META_LIST_NUMBERING_KEY
                    {
                        apply_list_numbering(&mut self.tag_records, &tag_stack, value);
                    }
                    if tag_enabled
                        && explicit_artifact_depth == 0
                        && suppressed_tag_depth == 0
                        && key == META_HTML_FIGURE_GROUP_KEY
                        && value == "true"
                    {
                        if let Some(record) = tag_stack
                            .last()
                            .and_then(|index| self.tag_records.get_mut(*index))
                        {
                            record.html_figure_group =
                                record.role == "Figure" && record.mcid.is_none();
                        }
                    }
                }
                Command::BeginTag {
                    role,
                    mcid,
                    alt,
                    scope,
                    column_span,
                    row_span,
                    group_only,
                    table_semantics,
                    ..
                } => {
                    if tag_enabled {
                        if explicit_artifact_depth > 0 || suppressed_tag_depth > 0 {
                            suppressed_tag_depth += 1;
                            continue;
                        }
                        let mcid = mcid.map(|source| {
                            if matches!(content_stream, TagContentStream::Form { .. }) {
                                let value = next_form_mcid;
                                next_form_mcid += 1;
                                value
                            } else {
                                source
                            }
                        });
                        let role_raw = role.clone();
                        let role = escape_pdf_name(role);
                        if *group_only {
                            out.push_str(&format!("/{role} BMC\n"));
                        } else if let Some(mcid) = mcid {
                            out.push_str(&format!("/{role} <</MCID {}>> BDC\n", mcid));
                        }
                        let parent = tag_stack.last().copied().or(inherited_parent);
                        let idx = self.tag_records.len();
                        self.tag_records.push(TagRecord {
                            page_index: page_index.unwrap_or(0),
                            content_stream,
                            mcid,
                            role: role_raw,
                            alt: alt.clone(),
                            actual_text: None,
                            scope: scope.clone(),
                            parent,
                            column_span: *column_span,
                            row_span: *row_span,
                            table_semantics: table_semantics.clone(),
                            table_document: self.current_tag_document,
                            structure_id: None,
                            list_numbering: None,
                            html_figure_group: false,
                            link_source: None,
                            group_source: None,
                            destination_sources: take_structure_destinations(
                                &mut pending_destinations,
                                &mut needs_document_destination,
                                self.current_link_document,
                            ),
                        });
                        tag_stack.push(idx);
                    }
                }
                Command::BeginTagActualText {
                    role,
                    mcid,
                    actual_text,
                } => {
                    if tag_enabled {
                        if explicit_artifact_depth > 0 || suppressed_tag_depth > 0 {
                            suppressed_tag_depth += 1;
                            continue;
                        }
                        let mcid = if matches!(content_stream, TagContentStream::Form { .. }) {
                            let value = next_form_mcid;
                            next_form_mcid += 1;
                            value
                        } else {
                            *mcid
                        };
                        let role_raw = role.clone();
                        let role = escape_pdf_name(role);
                        out.push_str(&format!(
                            "/{role} <</MCID {mcid} /ActualText {}>> BDC\n",
                            pdf_text_string(actual_text)
                        ));
                        let parent = tag_stack.last().copied().or(inherited_parent);
                        let idx = self.tag_records.len();
                        self.tag_records.push(TagRecord {
                            page_index: page_index.unwrap_or(0),
                            content_stream,
                            mcid: Some(mcid),
                            role: role_raw,
                            alt: None,
                            actual_text: Some(actual_text.clone()),
                            scope: None,
                            parent,
                            column_span: None,
                            row_span: None,
                            table_semantics: None,
                            table_document: self.current_tag_document,
                            structure_id: None,
                            list_numbering: None,
                            html_figure_group: false,
                            link_source: None,
                            group_source: None,
                            destination_sources: take_structure_destinations(
                                &mut pending_destinations,
                                &mut needs_document_destination,
                                self.current_link_document,
                            ),
                        });
                        tag_stack.push(idx);
                    }
                }
                Command::EndTag => {
                    if tag_enabled {
                        if suppressed_tag_depth > 0 {
                            suppressed_tag_depth -= 1;
                            continue;
                        }
                        out.push_str("EMC\n");
                        let _ = tag_stack.pop();
                    }
                }
                Command::BeginArtifact { subtype } => {
                    if let Some(subtype) = subtype.as_deref() {
                        out.push_str(&format!(
                            "/Artifact <</Subtype /{}>> BDC\n",
                            escape_pdf_name(subtype)
                        ));
                    } else {
                        out.push_str("/Artifact BMC\n");
                    }
                    marked_content_stack.push(true);
                    explicit_artifact_depth = explicit_artifact_depth.saturating_add(1);
                }
                Command::BeginOptionalContent { name } => {
                    self.optional_content_names.insert(name.clone());
                    out.push_str(&format!("/OC /{} BDC\n", escape_pdf_name(name)));
                    marked_content_stack.push(false);
                }
                Command::EndMarkedContent => {
                    out.push_str("EMC\n");
                    if marked_content_stack.pop() == Some(true) {
                        explicit_artifact_depth = explicit_artifact_depth.saturating_sub(1);
                    }
                }
                Command::SetFillColor(color) => {
                    current_fill = *color;
                    out.push_str(&color_to_pdf_fill(*color, self.options.color_space));
                }
                Command::SetStrokeColor(color) => {
                    out.push_str(&color_to_pdf_stroke(*color, self.options.color_space));
                }
                Command::SetLineWidth(width) => {
                    out.push_str(&format!("{} w\n", fmt_pt(*width)));
                }
                Command::SetLineCap(cap) => {
                    out.push_str(&format!("{} J\n", cap));
                }
                Command::SetLineJoin(join) => {
                    out.push_str(&format!("{} j\n", join));
                }
                Command::SetMiterLimit(limit) => {
                    out.push_str(&format!("{} M\n", fmt_pt(*limit)));
                }
                Command::SetDash { pattern, phase } => {
                    let pat = if pattern.is_empty() {
                        "[]".to_string()
                    } else {
                        let items = pattern
                            .iter()
                            .map(|v| fmt_pt(*v))
                            .collect::<Vec<_>>()
                            .join(" ");
                        format!("[{}]", items)
                    };
                    out.push_str(&format!("{} {} d\n", pat, fmt_pt(*phase)));
                }
                Command::SetOpacity { fill, stroke } => {
                    // Map opacity to an ExtGState resource. We quantize to 0..1000.
                    let k = ((*fill * 1000.0).round() as i32).clamp(0, 1000) as u16;
                    let ks = ((*stroke * 1000.0).round() as i32).clamp(0, 1000) as u16;
                    if let Some(name) = self.ensure_extgstate((k, ks))? {
                        out.push_str(&format!("/{} gs\n", name));
                    }
                }
                Command::SetBlendMode { mode } => {
                    if let Some(name) = self.ensure_blend_extgstate(*mode)? {
                        out.push_str(&format!("/{} gs\n", name));
                    }
                }
                Command::ApplyBackdropFilter { .. } => {}
                Command::SetFontName(name) => {
                    current_font_name = name.clone();
                }
                Command::SetFontSize(size) => {
                    current_font_size = *size;
                }
                Command::SetTextRenderingMode(mode) => {
                    current_text_rendering_mode = (*mode).min(7);
                    out.push_str(&format!("{} Tr\n", (*mode).min(7)));
                }
                Command::ClipRect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    let draw_y = page_height - *y - *height;
                    out.push_str(&format!(
                        "{} {} {} {} re\nW\nn\n",
                        fmt_pt(*x),
                        fmt_pt(draw_y),
                        fmt_pt(*width),
                        fmt_pt(*height)
                    ));
                }
                Command::ClipPath { evenodd } => {
                    if *evenodd {
                        out.push_str("W*\n");
                    } else {
                        out.push_str("W\n");
                    }
                    out.push_str("n\n");
                }
                Command::ShadingFill(shading) => {
                    if matches!(shading, Shading::Conic { .. }) {
                        self.append_conic_shading(&mut out, shading, page_height)?;
                    } else {
                        let key = hash_shading_at_height(shading, page_height);
                        if let Some((name, alpha_gs)) =
                            self.ensure_shading(key, shading, page_height)?
                        {
                            if let Some(alpha_gs) = alpha_gs {
                                out.push_str("q\n");
                                out.push_str(&format!("/{} gs\n", alpha_gs));
                                out.push_str(&format!("/{} sh\n", name));
                                out.push_str("Q\n");
                            } else {
                                out.push_str(&format!("/{} sh\n", name));
                            }
                        }
                    }
                }
                Command::MoveTo { x, y } => {
                    out.push_str(&format!("{} {} m\n", fmt_pt(*x), fmt_pt(page_height - *y)));
                }
                Command::LineTo { x, y } => {
                    out.push_str(&format!("{} {} l\n", fmt_pt(*x), fmt_pt(page_height - *y)));
                }
                Command::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    out.push_str(&format!(
                        "{} {} {} {} {} {} c\n",
                        fmt_pt(*x1),
                        fmt_pt(page_height - *y1),
                        fmt_pt(*x2),
                        fmt_pt(page_height - *y2),
                        fmt_pt(*x),
                        fmt_pt(page_height - *y),
                    ));
                }
                Command::ClosePath => out.push_str("h\n"),
                Command::Fill => out.push_str("f\n"),
                Command::FillEvenOdd => out.push_str("f*\n"),
                Command::Stroke => out.push_str("S\n"),
                Command::FillStroke => out.push_str("B\n"),
                Command::FillStrokeEvenOdd => out.push_str("B*\n"),
                Command::DrawString { x, y, text } => {
                    if emitted_paired_text {
                        emitted_paired_text = false;
                        continue;
                    }
                    let (x, text) = compiled_flow_override
                        .map(|value| (value.x, value.text.as_ref()))
                        .unwrap_or((*x, text.as_str()));
                    let placement = CompiledFlowTextPlacement::Normal { y: *y };
                    let start = out.len();
                    if !self.append_text_paint(
                        &mut out,
                        &current_font_name,
                        current_font_size,
                        page_height,
                        placement,
                        x,
                        text,
                        compiled_flow_override.and_then(|value| value.shaped.as_ref()),
                        current_text_rendering_mode == 0 && compiled_flow_override.is_none(),
                    )? {
                        continue;
                    }
                    if compiled_flow_override.is_some() {
                        if let Some(capture) = compiled_flow_capture.as_deref_mut() {
                            capture.push(CompiledFlowRenderedSlot {
                                start,
                                end: out.len(),
                                paint: CompiledFlowPaintSlot {
                                    command: command_index,
                                    font_name: current_font_name.clone(),
                                    font_size: current_font_size,
                                    placement,
                                },
                            });
                        }
                    }
                }
                Command::DrawStringTransformed {
                    x,
                    y,
                    text,
                    m00,
                    m01,
                    m10,
                    m11,
                } => {
                    if emitted_paired_text {
                        emitted_paired_text = false;
                        continue;
                    }
                    let (x, text) = compiled_flow_override
                        .map(|value| (value.x, value.text.as_ref()))
                        .unwrap_or((*x, text.as_str()));
                    let placement = CompiledFlowTextPlacement::Transformed {
                        y: *y,
                        m00: *m00,
                        m01: *m01,
                        m10: *m10,
                        m11: *m11,
                    };
                    let start = out.len();
                    if !self.append_text_paint(
                        &mut out,
                        &current_font_name,
                        current_font_size,
                        page_height,
                        placement,
                        x,
                        text,
                        compiled_flow_override.and_then(|value| value.shaped.as_ref()),
                        current_text_rendering_mode == 0 && compiled_flow_override.is_none(),
                    )? {
                        continue;
                    }
                    if compiled_flow_override.is_some() {
                        if let Some(capture) = compiled_flow_capture.as_deref_mut() {
                            capture.push(CompiledFlowRenderedSlot {
                                start,
                                end: out.len(),
                                paint: CompiledFlowPaintSlot {
                                    command: command_index,
                                    font_name: current_font_name.clone(),
                                    font_size: current_font_size,
                                    placement,
                                },
                            });
                        }
                    }
                }
                Command::DrawGlyphRun {
                    x,
                    y,
                    glyph_ids,
                    advances,
                    m00,
                    m01,
                    m10,
                    m11,
                } => {
                    // draw_registered_text_run_browser_fallback also records
                    // logical text for non-PDF consumers. A mapped Type 3
                    // glyph already supplies the text to a PDF reader.
                    if current_text_rendering_mode == 0
                        && page_text
                        && self.options.unicode_support
                        && self.options.shape_text
                        && matches!(
                            self.options.pdf_profile,
                            PdfProfile::None
                                | PdfProfile::Tagged
                                | PdfProfile::PdfUa1
                                | PdfProfile::PdfUa2
                        )
                        && compiled_flow_overrides
                            .get(next_override)
                            .is_none_or(|slot| slot.command > command_index + 3)
                    {
                        emitted_paired_text = self.map_cff_fallback_pair(
                            &current_font_name,
                            current_font_size,
                            &commands[command_index..],
                        )?;
                    }
                    let mut pen_x = *x;
                    let mut pen_y = page_height - *y;
                    for (index, glyph_id) in glyph_ids.iter().copied().enumerate() {
                        if let Some(resource) =
                            self.ensure_type3_glyph(&current_font_name, glyph_id, 0)?
                        {
                            out.push_str("BT\n");
                            out.push_str(&format!(
                                "/{} {} Tf\n",
                                resource,
                                fmt_pt(current_font_size)
                            ));
                            out.push_str(&format!(
                                "{} {} {} {} {} {} Tm\n",
                                fmt(*m00),
                                fmt(*m01),
                                fmt(*m10),
                                fmt(*m11),
                                fmt_pt(pen_x),
                                fmt_pt(pen_y),
                            ));
                            out.push_str(&format!("<{:02X}> Tj\nET\n", glyph_id & 0x00ff));
                        }
                        if let Some((advance_x, advance_y)) = advances.get(index) {
                            pen_x = pen_x + *advance_x;
                            pen_y = pen_y + *advance_y;
                        }
                    }
                }
                Command::DrawSyntheticBoldGlyphRun {
                    x,
                    y,
                    glyph_ids,
                    advances,
                    offsets,
                    stroke_width,
                } => {
                    // Like the Type 3 glyphs this replaces, only invisible
                    // text mode suppresses paint (ISO 32000-1, 9.3.6).
                    if current_text_rendering_mode == 3 {
                        continue;
                    }
                    let synthetic_bold_millionths =
                        synthetic_bold_ratio_millionths(*stroke_width, current_font_size);
                    // CSS pairs paint-only outlines with a searchable text run.
                    // Eligible runs can instead carry their own text. Preserve
                    // the original pair in standalone untagged forms and
                    // print/archive profiles.
                    // Compiled-flow substitutions must still reach DrawString.
                    if current_text_rendering_mode == 0
                        && matches!(
                            self.options.pdf_profile,
                            PdfProfile::None
                                | PdfProfile::Tagged
                                | PdfProfile::PdfUa1
                                | PdfProfile::PdfUa2
                        )
                        && self.options.unicode_support
                        && self.options.shape_text
                        && page_text
                        && !compiled_flow_overrides
                            .get(next_override)
                            .is_some_and(|slot| slot.command <= command_index + 4)
                        && synthetic_bold_millionths != 0
                    {
                        // A compiled substitution ends the available paint span.
                        let limit = compiled_flow_overrides
                            .get(next_override)
                            .map_or(commands.len(), |slot| slot.command);
                        if let Some(last) = self.append_searchable_bold(
                            &mut out,
                            &current_font_name,
                            current_font_size,
                            page_height,
                            &commands[..limit],
                            command_index,
                            synthetic_bold_millionths,
                        )? {
                            resume_at = last + 1;
                            emitted_paired_text = true;
                            continue;
                        }
                    }
                    let mut pen_x = *x;
                    let mut pen_y = *y;
                    for (index, glyph_id) in glyph_ids.iter().copied().enumerate() {
                        let offset = offsets.get(index).copied().unwrap_or((Pt::ZERO, Pt::ZERO));
                        if let Some(resource) = self.ensure_glyph_paint_form(
                            &current_font_name,
                            glyph_id,
                            synthetic_bold_millionths,
                        )? {
                            // The authored text is emitted once by the following
                            // invisible DrawString. Painting these same glyphs as
                            // Type 3 text makes readers extract both copies.
                            out.push_str(&format!(
                                "q\n{} 0 0 {} {} {} cm\n/{} Do\nQ\n",
                                format_fixed(current_font_size.to_milli_i64(), 6),
                                format_fixed(-current_font_size.to_milli_i64(), 6),
                                fmt_pt(pen_x + offset.0),
                                fmt_pt(page_height - pen_y - offset.1),
                                resource,
                            ));
                        }
                        if let Some((advance_x, advance_y)) = advances.get(index) {
                            pen_x = pen_x + *advance_x;
                            pen_y = pen_y + *advance_y;
                        }
                    }
                }
                Command::DrawRect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    let draw_y = page_height - *y - *height;
                    out.push_str(&format!(
                        "{} {} {} {} re\nf\n",
                        fmt_pt(*x),
                        fmt_pt(draw_y),
                        fmt_pt(*width),
                        fmt_pt(*height)
                    ));
                }
                Command::DrawImage {
                    x,
                    y,
                    width,
                    height,
                    resource_id,
                    source_clip,
                    ..
                } => {
                    let image = if let Some(source_clip) = source_clip {
                        self.ensure_image_variant(resource_id, *source_clip, *width, *height)?
                    } else {
                        self.ensure_image(resource_id)?.map(|name| (name, None))
                    };
                    if let Some((name, source_crop)) = image {
                        let (draw_x, draw_top, draw_width, draw_height) = source_crop
                            .map(|crop| {
                                source_clip
                                    .as_ref()
                                    .copied()
                                    .expect("resolved crop has a source clip")
                                    .snap_target_rect(crop.target_rect(*x, *y, *width, *height))
                            })
                            .unwrap_or((*x, *y, *width, *height));
                        let draw_y = page_height - draw_top - draw_height;
                        out.push_str("q\n");
                        out.push_str(&format!(
                            "{} 0 0 {} {} {} cm\n",
                            fmt_pt(draw_width),
                            fmt_pt(draw_height),
                            fmt_pt(draw_x),
                            fmt_pt(draw_y)
                        ));
                        out.push_str(&format!("/{} Do\n", name));
                        out.push_str("Q\n");
                    } else {
                        // Image missing: draw a solid block to avoid silent layout shifts.
                        out.push_str(&color_to_pdf_fill(current_fill, self.options.color_space));
                    }
                }
                Command::DefineForm {
                    resource_id,
                    width,
                    height,
                    commands,
                } => {
                    self.declare_form_definition(resource_id, *width, *height, commands, false);
                }
                Command::DefineIsolatedForm {
                    resource_id,
                    width,
                    height,
                    commands,
                } => {
                    self.declare_form_definition(resource_id, *width, *height, commands, true);
                }
                Command::DrawForm {
                    x,
                    y,
                    width,
                    height,
                    resource_id,
                } => {
                    let form_name = if semantic_form {
                        let destinations = take_structure_destinations(
                            &mut pending_destinations,
                            &mut needs_document_destination,
                            self.current_link_document,
                        );
                        self.ensure_semantic_form(
                            resource_id,
                            page_index.unwrap(),
                            tag_stack.last().copied().or(inherited_parent),
                            destinations,
                            group_scope,
                            None,
                        )?
                    } else {
                        self.ensure_registered_form(resource_id)?
                    };
                    if let Some(name) = form_name {
                        let draw_y = page_height - *y - *height;
                        let (sx, sy) = self
                            .form_size_map
                            .get(resource_id)
                            .map(|size| {
                                let sx = if size.width.to_f32() > 0.0 {
                                    width.to_f32() / size.width.to_f32()
                                } else {
                                    1.0
                                };
                                let sy = if size.height.to_f32() > 0.0 {
                                    height.to_f32() / size.height.to_f32()
                                } else {
                                    1.0
                                };
                                (sx, sy)
                            })
                            .unwrap_or((1.0, 1.0));

                        out.push_str("q\n");
                        out.push_str(&format!(
                            "{} 0 0 {} {} {} cm\n",
                            fmt(sx),
                            fmt(sy),
                            fmt_pt(*x),
                            fmt_pt(draw_y)
                        ));
                        out.push_str(&format!("/{} Do\n", name));
                        out.push_str("Q\n");
                    }
                }
                Command::DrawFilteredForm {
                    x,
                    y,
                    width,
                    height,
                    resource_id,
                    filter,
                    css_shadow,
                } => {
                    let Some((form_width, form_height, form_commands)) =
                        self.form_definition_map.get(resource_id).cloned()
                    else {
                        continue;
                    };
                    let (raster_x, raster_y) = filter_raster_offset
                        .map(|(offset_x, offset_y)| (*x + offset_x, *y + offset_y))
                        .unwrap_or((*x, *y));
                    let raster = crate::raster::rasterize_filtered_form(
                        self.page_size.width,
                        self.page_size.height,
                        form_width,
                        form_height,
                        &form_commands,
                        raster_x,
                        raster_y,
                        *width,
                        *height,
                        filter,
                        *css_shadow,
                        PDF_FILTER_RASTER_DPI,
                        self.registry,
                        self.options.shape_text,
                    )
                    .map_err(|error| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("filtered form rasterization failed: {error}"),
                        )
                    })?;
                    let Some(raster) = raster else {
                        continue;
                    };
                    let Some(image) = image_data_from_premultiplied_rgba(
                        raster.pixel_width,
                        raster.pixel_height,
                        &raster.premultiplied_rgba,
                    ) else {
                        continue;
                    };
                    let image_key = format!(
                        "__fullbleed_filter_{:016x}_{}x{}",
                        hash_bytes(&raster.premultiplied_rgba),
                        raster.pixel_width,
                        raster.pixel_height,
                    );
                    if let Some(name) = self.ensure_image_data(&image_key, image)? {
                        let points_per_pixel = 72.0 / PDF_FILTER_RASTER_DPI as f32;
                        let (emit_x, emit_y) = filter_raster_offset
                            .map(|(offset_x, offset_y)| (raster.x - offset_x, raster.y - offset_y))
                            .unwrap_or((raster.x, raster.y));
                        let device_x = filter_device_coordinate(emit_x);
                        let device_top = filter_device_coordinate(emit_y);
                        let device_bottom = device_top + f64::from(raster.pixel_height);
                        out.push_str("q\n");
                        if filter_raster_is_point_grid_aligned(
                            device_x,
                            device_top,
                            raster.pixel_width,
                            raster.pixel_height,
                        ) {
                            // The print-device tile maps to exact six-point
                            // increments, so collapse the two image matrices.
                            // This avoids a redundant CTM concatenation under
                            // the page's print-phase wrapper without rounding
                            // any device coordinate or resampling the image.
                            let point_scale = 72.0 / f64::from(PDF_FILTER_RASTER_DPI);
                            let image_width = f64::from(raster.pixel_width) * point_scale;
                            let image_height = f64::from(raster.pixel_height) * point_scale;
                            let image_x = device_x * point_scale;
                            let image_bottom =
                                f64::from(page_height.to_f32()) - device_bottom * point_scale;
                            out.push_str(&format!(
                                "{} 0 0 {} {} {} cm\n",
                                fmt_pdf_f64(image_width, 9),
                                fmt_pdf_f64(image_height, 9),
                                fmt_pdf_f64(image_x, 9),
                                fmt_pdf_f64(image_bottom, 9),
                            ));
                        } else {
                            out.push_str(&format!(
                                "{} 0 0 -{} 0 {} cm\n",
                                fmt(points_per_pixel),
                                fmt(points_per_pixel),
                                fmt_pt(page_height),
                            ));
                            out.push_str(&format!(
                                "{} 0 0 -{} {} {} cm\n",
                                raster.pixel_width,
                                raster.pixel_height,
                                fmt_pdf_f64(device_x, 9),
                                fmt_pdf_f64(device_bottom, 9),
                            ));
                        }
                        out.push_str(&format!("/{} Do\n", name));
                        out.push_str("Q\n");
                    }
                }
                Command::DrawMaskedForm {
                    x,
                    y,
                    width,
                    height,
                    resource_id,
                    layers,
                } => {
                    let Some((form_width, form_height, form_commands)) =
                        self.form_definition_map.get(resource_id).cloned()
                    else {
                        continue;
                    };
                    let mut raster_layers = Vec::with_capacity(layers.len());
                    let mut complete = true;
                    for layer in layers {
                        let Some((layer_width, layer_height, layer_commands)) =
                            self.form_definition_map.get(&layer.resource_id).cloned()
                        else {
                            complete = false;
                            break;
                        };
                        raster_layers.push(crate::raster::MaskedFormRasterLayer {
                            program: layer.clone(),
                            width: layer_width,
                            height: layer_height,
                            commands: layer_commands,
                        });
                    }
                    if !complete {
                        continue;
                    }

                    // A filtered form already carries an intrinsic image soft
                    // mask for its blurred alpha. Applying a second PDF soft
                    // mask around that image is not portable across consumers
                    // (Poppler, in particular, drops the outer mask). Execute
                    // the immutable filter and compiled mask together once at
                    // the authenticated print lattice, then cache the combined
                    // tile. Variable content that does not participate in the
                    // filter remains vector and this specialization is reused
                    // across repeated page programs.
                    if commands_contain_filtered_form(&form_commands) {
                        let mut flattened_key = format!(
                            "filtered-mask:{}:{}:{}:{}:{}:{}:{}:{}:{}",
                            resource_id,
                            self.page_size.width.to_milli_i64(),
                            self.page_size.height.to_milli_i64(),
                            x.to_milli_i64(),
                            y.to_milli_i64(),
                            width.to_milli_i64(),
                            height.to_milli_i64(),
                            PDF_FILTER_RASTER_DPI,
                            layers.len(),
                        );
                        for layer in &raster_layers {
                            flattened_key.push_str(&format!(
                                ":{}:{:?}:{:?}",
                                layer.program.resource_id,
                                layer.program.mode,
                                layer.program.composite,
                            ));
                        }
                        let raster = if let Some(cached) =
                            self.masked_form_raster_cache.get(&flattened_key).cloned()
                        {
                            cached
                        } else {
                            let rendered = crate::raster::rasterize_masked_form(
                                self.page_size.width,
                                self.page_size.height,
                                form_width,
                                form_height,
                                &form_commands,
                                &raster_layers,
                                &self.form_definition_map,
                                &self.form_isolated_map,
                                *x,
                                *y,
                                *width,
                                *height,
                                PDF_FILTER_RASTER_DPI,
                                self.registry,
                                self.options.shape_text,
                            )
                            .map_err(|error| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("filtered masked form rasterization failed: {error}"),
                                )
                            })?;
                            self.masked_form_raster_cache
                                .insert(flattened_key, rendered.clone());
                            rendered
                        };
                        let Some(raster) = raster else {
                            continue;
                        };
                        let Some(image) = image_data_from_premultiplied_rgba(
                            raster.pixel_width,
                            raster.pixel_height,
                            &raster.premultiplied_rgba,
                        ) else {
                            continue;
                        };
                        let image_key = format!(
                            "__fullbleed_filtered_mask_{:016x}_{}x{}",
                            hash_bytes(&raster.premultiplied_rgba),
                            raster.pixel_width,
                            raster.pixel_height,
                        );
                        if let Some(name) = self.ensure_image_data(&image_key, image)? {
                            let points_per_pixel = 72.0 / PDF_FILTER_RASTER_DPI as f32;
                            let device_x = filter_device_coordinate(raster.x);
                            let device_top = filter_device_coordinate(raster.y);
                            let device_bottom = device_top + f64::from(raster.pixel_height);
                            out.push_str("q\n");
                            if filter_raster_is_point_grid_aligned(
                                device_x,
                                device_top,
                                raster.pixel_width,
                                raster.pixel_height,
                            ) {
                                let point_scale = 72.0 / f64::from(PDF_FILTER_RASTER_DPI);
                                let image_width = f64::from(raster.pixel_width) * point_scale;
                                let image_height = f64::from(raster.pixel_height) * point_scale;
                                let image_x = device_x * point_scale;
                                let image_bottom =
                                    f64::from(page_height.to_f32()) - device_bottom * point_scale;
                                out.push_str(&format!(
                                    "{} 0 0 {} {} {} cm\n",
                                    fmt_pdf_f64(image_width, 9),
                                    fmt_pdf_f64(image_height, 9),
                                    fmt_pdf_f64(image_x, 9),
                                    fmt_pdf_f64(image_bottom, 9),
                                ));
                            } else {
                                out.push_str(&format!(
                                    "{} 0 0 -{} 0 {} cm\n",
                                    fmt(points_per_pixel),
                                    fmt(points_per_pixel),
                                    fmt_pt(page_height),
                                ));
                                out.push_str(&format!(
                                    "{} 0 0 -{} {} {} cm\n",
                                    raster.pixel_width,
                                    raster.pixel_height,
                                    fmt_pdf_f64(device_x, 9),
                                    fmt_pdf_f64(device_bottom, 9),
                                ));
                            }
                            out.push_str(&format!("/{} Do\n", name));
                            out.push_str("Q\n");
                        }
                        continue;
                    }

                    // The coverage program is independent of the source form.
                    // Cache it by compiled mask IR and target geometry so VDP
                    // bindings can change text/content without rerasterizing an
                    // immutable mask for every record.
                    let mut cache_key = format!(
                        "{}:{}:{}:{}:{}:{}",
                        form_width.to_milli_i64(),
                        form_height.to_milli_i64(),
                        width.to_milli_i64(),
                        height.to_milli_i64(),
                        PDF_FILTER_RASTER_DPI,
                        layers.len(),
                    );
                    for layer in &raster_layers {
                        cache_key.push_str(&format!(
                            ":{:?}:{:?}:{}:{}:{:016x}",
                            layer.program.mode,
                            layer.program.composite,
                            layer.width.to_milli_i64(),
                            layer.height.to_milli_i64(),
                            hash_bytes(format!("{:?}", layer.commands).as_bytes()),
                        ));
                    }
                    let hard_sample_rows = raster_layers.len() == 1
                        && commands_have_alpha_discontinuity(&raster_layers[0].commands);
                    cache_key.push_str(if hard_sample_rows {
                        ":hard-rows"
                    } else {
                        ":smooth-rows"
                    });
                    let vector_mask = (raster_layers.len() == 1
                        && matches!(
                            raster_layers[0].program.mode,
                            crate::flowable::MaskMode::MatchSource
                                | crate::flowable::MaskMode::Alpha
                        ))
                    .then(|| vector_alpha_mask_commands(&raster_layers[0].commands))
                    .flatten();
                    let mask_gs = if let Some(vector_commands) = vector_mask {
                        let vector_key = format!("vector:{cache_key}");
                        self.ensure_vector_mask_extgstate(
                            &vector_key,
                            &vector_commands,
                            raster_layers[0].width,
                            raster_layers[0].height,
                            form_width,
                            form_height,
                        )?
                    } else {
                        let raster = if let Some(cached) =
                            self.mask_coverage_raster_cache.get(&cache_key).cloned()
                        {
                            cached
                        } else {
                            let rendered = crate::raster::rasterize_mask_coverage(
                                &raster_layers,
                                *width,
                                *height,
                                PDF_FILTER_RASTER_DPI,
                                self.registry,
                                self.options.shape_text,
                            )
                            .map_err(|error| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("masked form rasterization failed: {error}"),
                                )
                            })?;
                            self.mask_coverage_raster_cache
                                .insert(cache_key.clone(), rendered.clone());
                            rendered
                        };
                        if let Some(raster) = raster {
                            self.ensure_mask_coverage_extgstate(
                                &cache_key,
                                &raster,
                                form_width,
                                form_height,
                                hard_sample_rows,
                            )?
                        } else {
                            None
                        }
                    };
                    let Some(mask_gs) = mask_gs else {
                        continue;
                    };
                    let sx = if form_width > Pt::ZERO {
                        width.to_f32() / form_width.to_f32()
                    } else {
                        1.0
                    };
                    let sy = if form_height > Pt::ZERO {
                        height.to_f32() / form_height.to_f32()
                    } else {
                        1.0
                    };
                    let phase_specialized = commands_contain_filtered_form(&form_commands)
                        && (sx - 1.0).abs() <= 1.0e-6
                        && (sy - 1.0).abs() <= 1.0e-6;
                    let form_name = if semantic_form {
                        let destinations = take_structure_destinations(
                            &mut pending_destinations,
                            &mut needs_document_destination,
                            self.current_link_document,
                        );
                        self.ensure_semantic_form(
                            resource_id,
                            page_index.unwrap(),
                            tag_stack.last().copied().or(inherited_parent),
                            destinations,
                            group_scope,
                            phase_specialized.then_some((*x, *y)),
                        )?
                    } else if phase_specialized {
                        self.ensure_registered_form_with_filter_offset(resource_id, (*x, *y))?
                    } else {
                        self.ensure_registered_form(resource_id)?
                    };
                    let Some(form_name) = form_name else {
                        continue;
                    };
                    let draw_y = page_height - *y - *height;
                    out.push_str("q\n");
                    out.push_str(&format!(
                        "{} 0 0 {} {} {} cm\n",
                        fmt(sx),
                        fmt(sy),
                        fmt_pt(*x),
                        fmt_pt(draw_y),
                    ));
                    out.push_str(&format!("/{} gs\n/{} Do\n", mask_gs, form_name));
                    out.push_str("Q\n");
                }
            }
        }
        if automatic_artifact_open {
            out.push_str("EMC\n");
        }
        self.retain_destination_context(
            pending_destinations.into_iter().flatten().collect(),
            inherited_parent,
            page_index.unwrap_or(0),
        );
        Ok(out)
    }

    fn retain_destination_context(
        &mut self,
        sources: Vec<(usize, String)>,
        parent: Option<usize>,
        page_index: usize,
    ) {
        let next_tag_index = self.tag_records.len();
        self.unowned_destinations
            .extend(sources.into_iter().map(|source| UnownedDestination {
                source,
                tag_document: self.current_tag_document,
                page_index,
                next_tag_index,
                parent,
            }));
    }

    fn ensure_offsets_len(&mut self, required_len: usize) {
        if self.offsets.len() < required_len {
            self.offsets.resize(required_len, 0);
        }
    }

    fn alloc_ids(&mut self, count: usize) -> usize {
        let start = self.next_id;
        self.next_id = self.next_id.saturating_add(count);
        self.ensure_offsets_len(self.next_id);
        start
    }

    fn write_structure_id_tree(
        &mut self,
        root: usize,
        ids: &BTreeMap<String, usize>,
    ) -> io::Result<()> {
        // Bounded fan-out is a wire-tree shape, not a document/record ceiling.
        const FANOUT: usize = 64;
        let entries: Vec<_> = ids.iter().collect();
        let mut level = Vec::new();
        for chunk in entries.chunks(FANOUT) {
            let first = chunk[0].0.as_str();
            let last = chunk[chunk.len() - 1].0.as_str();
            let id = if entries.len() <= FANOUT {
                root
            } else {
                self.alloc_ids(1)
            };
            let names = chunk
                .iter()
                .map(|(key, target)| format!("({key}) {target} 0 R"))
                .collect::<Vec<_>>()
                .join(" ");
            let limits = if id == root {
                String::new()
            } else {
                format!(" /Limits [({first}) ({last})]")
            };
            self.write_object(id, &format!("<< /Names [{names}]{limits} >>"))?;
            level.push((first, last, id));
        }
        while level.len() > 1 {
            let mut parents = Vec::new();
            for chunk in level.chunks(FANOUT) {
                let first = chunk[0].0;
                let last = chunk[chunk.len() - 1].1;
                let id = if level.len() <= FANOUT {
                    root
                } else {
                    self.alloc_ids(1)
                };
                let kids = chunk
                    .iter()
                    .map(|(_, _, child)| format!("{child} 0 R"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let limits = if id == root {
                    String::new()
                } else {
                    format!(" /Limits [({first}) ({last})]")
                };
                self.write_object(id, &format!("<< /Kids [{kids}]{limits} >>"))?;
                parents.push((first, last, id));
            }
            level = parents;
        }
        Ok(())
    }

    fn write_object(&mut self, obj_id: usize, body: &str) -> io::Result<()> {
        write_pdf_object(
            &mut self.writer,
            &mut self.offset,
            &mut self.offsets,
            obj_id,
            body,
        )
    }

    fn write_stream_object_bytes(
        &mut self,
        obj_id: usize,
        dict_entries: &str,
        data: &[u8],
    ) -> io::Result<()> {
        let hinted;
        let dict_entries = if self.options.pdf_profile == PdfProfile::PdfVt1
            && dict_entries.starts_with("/Type /XObject ")
        {
            // Resources are local to this file. Only explicitly color-managed,
            // opaque image payloads are asserted independent of inherited state.
            // Forms keep a conservative false encapsulation hint.
            let encapsulated = dict_entries.starts_with("/Type /XObject /Subtype /Image ")
                && dict_entries.contains(" /Intent /RelativeColorimetric")
                && !dict_entries.contains(" /SMask ");
            hinted = format!("{dict_entries} /GTS_Scope /File /GTS_Encapsulated {encapsulated}");
            hinted.as_str()
        } else {
            dict_entries
        };
        write_pdf_stream_object(
            &mut self.writer,
            &mut self.offset,
            &mut self.offsets,
            obj_id,
            dict_entries,
            data,
        )
    }

    fn write_content_stream_object(
        &mut self,
        obj_id: usize,
        dict_entries: &str,
        content: &[u8],
    ) -> io::Result<()> {
        self.content_stream_raw_bytes = self.content_stream_raw_bytes.saturating_add(content.len());
        let should_compress = self.options.compress_content_streams
            && content.len() >= self.options.compress_content_stream_min_bytes;
        if should_compress {
            let compressed = flate_compress(content);
            self.content_stream_encoded_bytes = self
                .content_stream_encoded_bytes
                .saturating_add(compressed.len());
            self.content_stream_compressed_count =
                self.content_stream_compressed_count.saturating_add(1);
            let mut dict = String::new();
            if !dict_entries.trim().is_empty() {
                dict.push_str(dict_entries.trim());
                dict.push(' ');
            }
            dict.push_str("/Filter /FlateDecode");
            self.write_stream_object_bytes(obj_id, &dict, &compressed)
        } else {
            self.content_stream_encoded_bytes = self
                .content_stream_encoded_bytes
                .saturating_add(content.len());
            self.write_stream_object_bytes(obj_id, dict_entries, content)
        }
    }

    fn write_uncompressed_content_stream_object(
        &mut self,
        obj_id: usize,
        dict_entries: &str,
        content: &[u8],
    ) -> io::Result<()> {
        self.content_stream_raw_bytes = self.content_stream_raw_bytes.saturating_add(content.len());
        self.content_stream_encoded_bytes = self
            .content_stream_encoded_bytes
            .saturating_add(content.len());
        self.write_stream_object_bytes(obj_id, dict_entries, content)
    }

    fn write_image_smask_stream_object(
        &mut self,
        obj_id: usize,
        alpha: &AlphaData,
    ) -> io::Result<()> {
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent {} /Interpolate false /Filter {}",
            alpha.width, alpha.height, alpha.bits_per_component, alpha.filter
        );
        self.write_stream_object_bytes(obj_id, &dict, &alpha.data)
    }

    fn write_image_stream_object(
        &mut self,
        obj_id: usize,
        image: &ImageData,
        smask_id: Option<usize>,
    ) -> io::Result<()> {
        let smask = smask_id
            .map(|id| format!(" /SMask {} 0 R", id))
            .unwrap_or_default();
        let decode = image
            .decode
            .map(|value| format!(" /Decode {value}"))
            .unwrap_or_default();
        let predictor = if image.png_predictor {
            let colors = match image.color_space {
                ImageColorSpace::Gray | ImageColorSpace::Indexed(_) => 1,
                ImageColorSpace::Rgb => 3,
                ImageColorSpace::Cmyk => 4,
            };
            format!(
                " /DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent {} /Columns {} >>",
                image.bits_per_component, image.width
            )
        } else {
            String::new()
        };
        let intent = if self.options.pdf_profile == PdfProfile::PdfVt1 && smask_id.is_none() {
            " /Intent /RelativeColorimetric"
        } else {
            ""
        };
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent {} /Interpolate false /Filter {}{predictor}{}{}{}",
            image.width,
            image.height,
            image.color_space,
            image.bits_per_component,
            image.filter,
            decode,
            smask,
            intent
        );
        self.write_stream_object_bytes(obj_id, &dict, &image.data)
    }

    fn write_font_file_stream_object(
        &mut self,
        obj_id: usize,
        data: &[u8],
        compressed: Option<&[u8]>,
        kind: FontProgramKind,
        source_len: usize,
        subset_glyphs: Option<usize>,
    ) -> io::Result<()> {
        let mut dict = format!("/Length1 {}", data.len());
        if matches!(kind, FontProgramKind::OpenTypeCff) {
            dict.push_str(if data.starts_with(b"OTTO") {
                " /Subtype /OpenType"
            } else {
                " /Subtype /CIDFontType0C"
            });
        }
        self.font_program_source_bytes = self.font_program_source_bytes.saturating_add(source_len);
        self.font_program_subset_bytes = self.font_program_subset_bytes.saturating_add(data.len());
        if let Some(glyphs) = subset_glyphs {
            self.font_program_subset_count = self.font_program_subset_count.saturating_add(1);
            self.font_program_subset_glyphs =
                self.font_program_subset_glyphs.saturating_add(glyphs);
        }
        if let Some(compressed) = compressed.filter(|encoded| encoded.len() < data.len()) {
            dict.push_str(" /Filter /FlateDecode");
            self.font_program_encoded_bytes = self
                .font_program_encoded_bytes
                .saturating_add(compressed.len());
            self.font_program_compressed_count =
                self.font_program_compressed_count.saturating_add(1);
            return self.write_stream_object_bytes(obj_id, &dict, compressed);
        }
        self.font_program_encoded_bytes =
            self.font_program_encoded_bytes.saturating_add(data.len());
        self.write_stream_object_bytes(obj_id, &dict, data)
    }

    fn write_icc_profile_stream_object(
        &mut self,
        obj_id: usize,
        data: &[u8],
        n_components: u8,
    ) -> io::Result<()> {
        self.write_stream_object_bytes(obj_id, &format!("/N {}", n_components), data)
    }

    fn ensure_page_node(&mut self) -> usize {
        let needs_new = self
            .current_node
            .as_ref()
            .map(|n| n.kids.len() >= PDF_PAGE_NODE_MAX_KIDS)
            .unwrap_or(true);
        if needs_new {
            if let Some(node) = self.current_node.take() {
                self.page_nodes.push(node);
            }
            let id = self.alloc_ids(1);
            self.current_node = Some(PdfPageNode {
                id,
                kids: Vec::with_capacity(PDF_PAGE_NODE_MAX_KIDS),
            });
        }
        self.current_node
            .as_ref()
            .map(|n| n.id)
            .unwrap_or(PDF_PAGES_ID)
    }

    fn canonical_font_name(&self, name: &str) -> String {
        let trimmed = name.trim().trim_matches('"').trim_matches('\'');
        if let Some(registry) = self.registry {
            if let Some(font) = registry.resolve(trimmed) {
                return font.name.clone();
            }
        }
        trimmed.to_string()
    }

    fn record_doc_font_usage(&mut self, logical_name: &str) {
        self.doc_font_usage
            .entry(self.current_doc_id)
            .or_default()
            .insert(logical_name.to_string());
    }

    fn font_key(&self, name: &str) -> String {
        normalize_font_key(&self.canonical_font_name(name))
    }

    fn ensure_font(&mut self, name: &str) -> io::Result<()> {
        let logical_name = self.canonical_font_name(name);
        let key = self.font_key(&logical_name);
        if self.fonts.contains_key(&key) {
            self.record_doc_font_usage(&logical_name);
            return Ok(());
        }

        let resource = format!("F{}", self.next_font_resource);
        self.next_font_resource += 1;

        let (kind, encoding, font_data) =
            stream_font_selection(self.registry, &self.options, &logical_name)?;

        let start_id = self.alloc_ids(match kind {
            StreamFontKind::Type1 => 1,
            StreamFontKind::TrueTypeWinAnsi => 3,
            StreamFontKind::TrueTypeIdentityH => 5,
        });

        // Cached page programs skip normal glyph collection. Restore their
        // complete subset when the font is first used, including on an uncached
        // page. Allocating fonts eagerly would reorder objects relative to
        // glyph-paint forms and change otherwise identical PDF bytes.
        let glyph_map = self
            .compiled_flow_page_programs
            .font_seeds
            .iter()
            .find(|seed| self.font_key(&seed.logical_name) == key)
            .map(|seed| (*seed.glyph_map).clone())
            .unwrap_or_default();
        self.fonts.insert(
            key,
            StreamFont {
                logical_name: logical_name.clone(),
                resource,
                encoding,
                start_id,
                kind,
                glyph_map,
                color: if self.options.pdf_profile == PdfProfile::None {
                    font_data.and_then(color::Forms::new)
                } else {
                    None
                },
                font_data,
            },
        );
        self.record_doc_font_usage(&logical_name);
        Ok(())
    }

    /// Record the original character on each Type 3 code instead of
    /// painting the invisible text a second time. Only consume an exact
    /// CFF fallback pair. Standalone runs and substitutions stay independent.
    fn map_cff_fallback_pair(
        &mut self,
        name: &str,
        size: Pt,
        commands: &[Command],
    ) -> io::Result<bool> {
        let [
            Command::DrawGlyphRun {
                x,
                y,
                glyph_ids,
                advances,
                m00: 1.0,
                m01: 0.0,
                m10: 0.0,
                m11: 1.0,
            },
            Command::SaveState,
            Command::SetTextRenderingMode(3),
            Command::DrawString { x: tx, y: ty, text },
            Command::RestoreState,
            ..,
        ] = commands
        else {
            return Ok(false);
        };
        if glyph_ids.is_empty()
            || advances.len() != glyph_ids.len()
            || *y != *ty + size
            || (tx != x && *tx != crate::flowable::browser_registered_text_paint_x(*x))
        {
            return Ok(false);
        }
        let logical_name = self.canonical_font_name(name);
        let Some(registry) = self.registry else {
            return Ok(false);
        };
        if !registry.is_opentype_cff(&logical_name)
            || uses_win_ansi(registry, &self.options, &logical_name)
        {
            return Ok(false);
        }
        let text = crate::text_shape::decode_shape_options(text).1;
        let mut chars = text.chars();
        let mut mapping = BTreeMap::new();
        for (&gid, &advance) in glyph_ids.iter().zip(advances) {
            let Some(ch) = chars.next() else {
                return Ok(false);
            };
            if gid == 0
                || registry.map_glyph_id_for_char(&logical_name, ch) != gid
                || advance
                    != (
                        size.mul_ratio(i32::from(registry.glyph_advance(&logical_name, gid)), 1000),
                        Pt::ZERO,
                    )
                || registry.glyph_outline_for_id(&logical_name, gid).is_none()
                || mapping.insert(gid, ch).is_some_and(|prior| prior != ch)
            {
                return Ok(false);
            }
        }
        if chars.next().is_some() {
            return Ok(false);
        }
        // write_type3_font uses the embedded source font's glyph map
        // to build its single-byte ToUnicode CMap. Keep that subset intact.
        self.ensure_font(&logical_name)?;
        let key = self.font_key(&logical_name);
        let Some(source) = self.fonts.get_mut(&key) else {
            return Ok(false);
        };
        if mapping.iter().any(|(id, ch)| {
            source
                .glyph_map
                .direct
                .get(id)
                .is_some_and(|prior| !prior.chars().eq(std::iter::once(*ch)))
        }) {
            return Ok(false);
        }
        for (id, ch) in mapping {
            source
                .glyph_map
                .direct
                .entry(id)
                .or_insert_with(|| ch.to_string());
        }
        Ok(true)
    }

    /// Return the index of the final paint command represented by this
    /// text object. The caller still restores its state and skips its text copy.
    fn append_searchable_bold(
        &mut self,
        out: &mut String,
        name: &str,
        size: Pt,
        page_height: Pt,
        commands: &[Command],
        index: usize,
        weight: u32,
    ) -> io::Result<Option<usize>> {
        // Match only the complete paint/text pair emitted by
        // draw_registered_text_run. A standalone paint has no semantics.
        let [
            Command::DrawSyntheticBoldGlyphRun {
                x,
                y,
                glyph_ids,
                advances,
                offsets,
                ..
            },
            Command::RestoreState,
            Command::SaveState,
            Command::SetTextRenderingMode(3),
            paired,
            Command::RestoreState,
            Command::SetTextRenderingMode(0),
            ..,
        ] = &commands[index..]
        else {
            return Ok(None);
        };
        let (encoded, origin, baseline) = match paired {
            Command::DrawString { x: tx, y: ty, text } if tx == x => {
                let phase = *y - (*ty + size);
                if phase != Pt::ZERO && phase != Pt::from_milli_i64(120) {
                    return Ok(None);
                }
                (text, *tx, page_height - *ty - size)
            }
            Command::DrawStringTransformed {
                x: tx,
                y: ty,
                text,
                m00: 1.0,
                m01: 0.0,
                m10,
                m11: 1.0,
            } => {
                // The slant is already in the graphics state around the
                // paint origin. Move back to the authored baseline in that
                // coordinate system, without applying the shear twice.
                let [
                    ..,
                    Command::CssTransformOrigin {
                        x: ax,
                        y: ay,
                        inverse: false,
                    },
                    Command::ConcatMatrix {
                        a: 1.0,
                        b: 0.0,
                        c,
                        d: 1.0,
                        e,
                        f,
                    },
                    Command::CssTransformOrigin {
                        x: bx,
                        y: by,
                        inverse: true,
                    },
                ] = &commands[..index]
                else {
                    return Ok(None);
                };
                if ax != x
                    || ay != y
                    || bx != x
                    || by != y
                    || *c != -*m10
                    || *e != Pt::ZERO
                    || *f != Pt::ZERO
                {
                    return Ok(None);
                }
                (text, *tx - (*ty - (page_height - *y)) * *m10, *ty)
            }
            _ => return Ok(None),
        };
        let text = crate::text_shape::decode_shape_options(encoded).1;
        if text.is_empty()
            || glyph_ids.is_empty()
            || glyph_ids.len() > text.len()
            || offsets.len() != glyph_ids.len()
            || advances.len() != glyph_ids.len()
            || !text.bytes().all(|b| (b' '..=b'~').contains(&b))
            || offsets.iter().any(|&p| p != (Pt::ZERO, Pt::ZERO))
            || advances
                .iter()
                .any(|&(dx, dy)| dx <= Pt::ZERO || dy != Pt::ZERO)
        {
            return Ok(None);
        }
        let logical_name = self.canonical_font_name(name);
        let Some(registry) = self.registry else {
            return Ok(None);
        };
        if uses_win_ansi(registry, &self.options, &logical_name) {
            return Ok(None);
        }
        let Some(font) = registry.resolve(&logical_name) else {
            return Ok(None);
        };
        let Some(face) = SfntFace::parse(&font.data, 0).ok() else {
            return Ok(None);
        };
        let mut last = index;
        let mut tracking = None;
        let mut tj = String::from("[<");
        let mut checked = [false; 256];
        let key = (
            normalize_font_key(&logical_name),
            Type3Encoding::Ascii,
            weight,
        );
        let existing = self.type3_fonts.get(&key);
        let units = face.units_per_em().max(1);
        // Stage new codes until the entire run is known to be paintable.
        // Unsubstituted ASCII can borrow its original bytes without shaping again.
        let mut ligatures = BoldLigatures::default();
        let codes = if text.len() == glyph_ids.len() {
            std::borrow::Cow::Borrowed(text.as_bytes())
        } else {
            if let Some(font) = existing {
                ligatures.clone_from(&font.ligatures);
            }
            let Some(bytes) = ligatures.encode(&font.data, encoded, glyph_ids) else {
                return Ok(None);
            };
            std::borrow::Cow::Owned(bytes)
        };
        for (i, (&gid, &code)) in glyph_ids.iter().zip(codes.iter()).enumerate() {
            if gid == 0
                || (code.is_ascii() && font.metrics.glyph_id_for_char(char::from(code)) != gid)
            {
                return Ok(None);
            }
            let Some(width) = face.glyph_hor_advance(GlyphId(gid)) else {
                return Ok(None);
            };
            if !checked[code as usize] && !existing.is_some_and(|f| f.glyphs.contains_key(&code)) {
                if registry.glyph_outline_for_id(&logical_name, gid).is_none()
                    && !(code == b' ' && face.glyph_has_empty_truetype_program(GlyphId(gid)))
                {
                    return Ok(None);
                }
                checked[code as usize] = true;
            }
            tj.push_str(&format!("{code:02X}"));
            if glyph_ids.len() == 1 && code.is_ascii() {
                let mut left = *x;
                let mut step = None;
                while let Some((next, right)) = overlapping_bold_copy(commands, last) {
                    let stride = right - left;
                    if step.is_some_and(|value| value != stride) {
                        break;
                    }
                    step = Some(stride);
                    tj.push_str(&format!("{code:02X}"));
                    last = next;
                    left = right;
                }
                tracking = step.map(|stride| {
                    f64::from(stride.to_f32())
                        - f64::from(size.to_f32()) * f64::from(width) / f64::from(units)
                });
            }
            let advance = advances[i].0;
            if i + 1 != glyph_ids.len()
                && advance != size.mul_ratio(i32::from(width), i32::from(units))
            {
                let kern = 1000.0
                    * (f64::from(width) / f64::from(units)
                        - f64::from(advance.to_f32()) / f64::from(size.to_f32()));
                tj.push_str(&format!("> {} <", fmt_pdf_f64(kern, 6)));
            }
        }
        tj.push_str(">] TJ\n");
        // The finalized-PDF reader replays generated Type 3 glyphs from
        // the matching embedded source subset. Keep it complete even on
        // pages with no ordinary text, but emit no second text operation.
        self.ensure_font(&logical_name)?;
        let Some(source) = self.fonts.get_mut(&key.0) else {
            return Ok(None);
        };
        for (&gid, &code) in glyph_ids.iter().zip(codes.iter()) {
            source
                .glyph_map
                .direct
                .entry(gid)
                .or_insert_with(|| ligatures.source(code));
        }
        let font = self.type3_font(logical_name, Type3Encoding::Ascii, weight);
        if !ligatures.0.is_empty() {
            font.ligatures = ligatures;
        }
        font.glyphs
            .extend(codes.iter().copied().zip(glyph_ids.iter().copied()));
        out.push_str(&format!(
            "BT\n/{} {} Tf\n{} {} Td\n",
            font.resource,
            fmt_pt(size),
            fmt_pt(origin),
            fmt_pt(baseline),
        ));
        // Uniform tracking belongs to the text state. A large TJ
        // correction between letters can be read as a word separator.
        if let Some(spacing) = tracking {
            out.push_str(&format!("{} Tc\n", fmt_pdf_f64(spacing, 6)));
        }
        out.push_str(&tj);
        if tracking.is_some() {
            out.push_str("0 Tc\n");
        }
        out.push_str("ET\n");
        Ok(Some(last))
    }

    fn ensure_type3_glyph(
        &mut self,
        name: &str,
        glyph_id: u16,
        synthetic_bold_millionths: u32,
    ) -> io::Result<Option<String>> {
        if glyph_id == 0 {
            return Ok(None);
        }
        let logical_name = self.canonical_font_name(name);
        let Some(registry) = self.registry else {
            return Ok(None);
        };
        if registry
            .glyph_outline_for_id(&logical_name, glyph_id)
            .is_none()
        {
            return Ok(None);
        }

        let font = self.type3_font(
            logical_name,
            Type3Encoding::GlyphPage((glyph_id >> 8) as u8),
            synthetic_bold_millionths,
        );
        font.glyphs.insert(glyph_id as u8, glyph_id);
        Ok(Some(font.resource.clone()))
    }

    fn type3_font(
        &mut self,
        logical_name: String,
        encoding: Type3Encoding,
        synthetic_bold_millionths: u32,
    ) -> &mut Type3StreamFont {
        let key = (
            normalize_font_key(&logical_name),
            encoding,
            synthetic_bold_millionths,
        );
        if !self.type3_fonts.contains_key(&key) {
            let resource = format!("T3F{}", self.next_type3_resource);
            self.next_type3_resource += 1;
            let font_id = self.alloc_ids(1);
            self.type3_fonts.insert(
                key.clone(),
                Type3StreamFont {
                    logical_name: logical_name.clone(),
                    resource,
                    font_id,
                    encoding,
                    glyphs: BTreeMap::new(),
                    ligatures: BoldLigatures::default(),
                    synthetic_bold_millionths,
                },
            );
        }
        self.type3_fonts
            .get_mut(&key)
            .expect("registered Type 3 font")
    }

    fn ensure_glyph_paint_form(
        &mut self,
        name: &str,
        glyph_id: u16,
        synthetic_bold_millionths: u32,
    ) -> io::Result<Option<String>> {
        if glyph_id == 0 {
            return Ok(None);
        }
        let logical_name = self.canonical_font_name(name);
        let key = (
            normalize_font_key(&logical_name),
            glyph_id,
            synthetic_bold_millionths,
        );
        if let Some(resource) = self.glyph_form_map.get(&key) {
            return Ok(Some(resource.clone()));
        }
        let Some(outline) = self
            .registry
            .and_then(|registry| registry.glyph_outline_for_id(&logical_name, glyph_id))
        else {
            return Ok(None);
        };
        let (program, bbox, _) = glyph_outline_program(&outline, synthetic_bold_millionths);
        let resource = format!("GlyphPaint{}", self.glyph_form_map.len() + 1);
        let object_id = self.alloc_ids(1);
        let dictionary = format!(
            "/Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Resources << >>",
            fmt(bbox[0]),
            fmt(bbox[1]),
            fmt(bbox[2]),
            fmt(bbox[3]),
        );
        self.write_content_stream_object(object_id, &dictionary, program.as_bytes())?;
        self.form_resources.push((resource.clone(), object_id));
        self.glyph_form_map.insert(key, resource.clone());
        Ok(Some(resource))
    }

    fn write_type3_font(
        &mut self,
        font_state: &Type3StreamFont,
        registry: &FontRegistry,
        glyph_map: Option<&BTreeMap<u16, String>>,
    ) -> io::Result<()> {
        let direct = font_state.encoding == Type3Encoding::Ascii;
        let mut glyphs = Vec::with_capacity(font_state.glyphs.len());
        for (&code, &gid) in &font_state.glyphs {
            if let Some(outline) = registry.glyph_outline_for_id(&font_state.logical_name, gid) {
                let (program, bbox, width) =
                    type3_glyph_program(&outline, font_state.synthetic_bold_millionths);
                glyphs.push((code, gid, program, bbox, width));
            } else if direct && code == b' ' {
                // Advance-only spaces still have a character procedure, a width
                // and an explicit Unicode mapping for selection and copying.
                let (advance, units) = registry
                    .glyph_advance_units(&font_state.logical_name, gid)
                    .unwrap_or((0, 1));
                let width = f32::from(advance) * 1000.0 / f32::from(units);
                glyphs.push((
                    code,
                    gid,
                    format!("{} 0 0 0 0 0 d1\n", fmt(width)),
                    [0.0; 4],
                    width,
                ));
            }
        }
        if glyphs.is_empty() {
            return self.write_object(
                font_state.font_id,
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [0.001 0 0 -0.001 0 0] /CharProcs << >> /Encoding << /Type /Encoding /Differences [] >> /FirstChar 0 /LastChar 0 /Widths [0] /Resources << >> >>",
            );
        }

        // Distinct character codes can select the same glyph, e.g. in an
        // all-caps font. Keep each code in the encoding and ToUnicode map,
        // but write a single CharProcs entry and stream per glyph name.
        let mut pending: BTreeSet<_> = glyphs.iter().map(|g| g.1).collect();
        let stream_start = self.alloc_ids(pending.len() + 1);
        let notdef_id = stream_start;
        self.write_stream_object_bytes(notdef_id, "", b"0 0 d0\n")?;

        let mut char_procs = vec![format!("/.notdef {} 0 R", notdef_id)];
        let mut differences = Vec::with_capacity(glyphs.len() * 2);
        let mut widths_by_code = BTreeMap::new();
        let mut font_bbox = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for &(code, glyph_id, ref program, bbox, width) in &glyphs {
            let glyph_name = format!("g{:04X}", glyph_id);
            if pending.remove(&glyph_id) {
                let object_id = stream_start + char_procs.len();
                self.write_content_stream_object(object_id, "", program.as_bytes())?;
                char_procs.push(format!("/{} {} 0 R", glyph_name, object_id));
            }
            differences.push(code.to_string());
            differences.push(format!("/{}", glyph_name));
            widths_by_code.insert(code, width);
            font_bbox[0] = font_bbox[0].min(bbox[0]);
            font_bbox[1] = font_bbox[1].min(bbox[1]);
            font_bbox[2] = font_bbox[2].max(bbox[2]);
            font_bbox[3] = font_bbox[3].max(bbox[3]);
        }

        let first_char = *widths_by_code.keys().next().unwrap_or(&0);
        let last_char = *widths_by_code.keys().next_back().unwrap_or(&first_char);
        let widths = (first_char..=last_char)
            .map(|code| fmt(*widths_by_code.get(&code).unwrap_or(&0.0)))
            .collect::<Vec<_>>()
            .join(" ");
        let base = format!(
            "{}-T3-{:02X}-B{}",
            sanitize_font_name(&font_state.logical_name),
            match font_state.encoding {
                Type3Encoding::GlyphPage(page) => page,
                // ASCII is the first code page. Bold weight separates
                // these resources from unstroked explicit glyph runs.
                Type3Encoding::Ascii => 0,
            },
            font_state.synthetic_bold_millionths,
        );
        let unicode_map: BTreeMap<u8, String> = glyphs
            .iter()
            .filter_map(|(code, gid, ..)| {
                let value = if direct {
                    font_state.ligatures.source(*code)
                } else {
                    glyph_map?.get(gid)?.clone()
                };
                Some((*code, value))
            })
            .collect();
        let to_unicode = if unicode_map.is_empty() {
            String::new()
        } else {
            let to_unicode_id = self.alloc_ids(1);
            let cmap = type3_to_unicode_cmap(&unicode_map);
            self.write_stream_object_bytes(to_unicode_id, "", cmap.as_bytes())?;
            format!(" /ToUnicode {} 0 R", to_unicode_id)
        };
        let object = format!(
            "<< /Type /Font /Subtype /Type3 /BaseFont /{} /FontBBox [{} {} {} {}] /FontMatrix [0.001 0 0 -0.001 0 0] /CharProcs << {} >> /Encoding << /Type /Encoding /Differences [{}] >> /FirstChar {} /LastChar {} /Widths [{}] /Resources << >>{} >>",
            base,
            fmt(font_bbox[0]),
            fmt(font_bbox[1]),
            fmt(font_bbox[2]),
            fmt(font_bbox[3]),
            char_procs.join(" "),
            differences.join(" "),
            first_char,
            last_char,
            widths,
            to_unicode,
        );
        self.write_object(font_state.font_id, &object)
    }

    fn ensure_image(&mut self, source: &str) -> io::Result<Option<String>> {
        if let Some(name) = self.image_name_map.get(source) {
            return Ok(Some(name.clone()));
        }
        let t_decode = Timer::now();
        let image = load_image(source, &self.options);
        if let Some(perf) = self.perf.as_deref() {
            let ms = t_decode.elapsed().as_secs_f64() * 1000.0;
            perf.log_span_ms("image.decode", None, ms);
            if let Some(img) = &image {
                let mut bytes = img.data.len() as u64;
                if let Some(alpha) = &img.alpha {
                    bytes += alpha.data.len() as u64;
                }
                perf.log_counts("image.decode", None, &[("bytes", bytes)]);
            } else {
                perf.log_counts("image.decode", None, &[("missing", 1)]);
            }
        }

        let Some(image) = image else {
            if let Some(logger) = self.debug.as_deref() {
                let cwd = std::env::current_dir()
                    .ok()
                    .and_then(|p| p.to_str().map(|s| s.to_string()))
                    .unwrap_or_else(|| "<unknown>".to_string());
                let json = format!(
                    "{{\"type\":\"pdf.image.missing\",\"source\":{},\"cwd\":{}}}",
                    json_escape(source),
                    json_escape(&cwd)
                );
                logger.log_json(&json);
            }
            return Ok(None);
        };

        self.ensure_image_data(source, image)
    }

    fn ensure_image_variant(
        &mut self,
        source: &str,
        source_clip: ImageSourceClip,
        target_width: Pt,
        target_height: Pt,
    ) -> io::Result<Option<(String, Option<ResolvedImageSourceCrop>)>> {
        let image_key = format!(
            "{source}\0fullbleed-source-clip:{}:{}:{}:{}:{}:{}",
            source_clip.left.to_milli_i64(),
            source_clip.top.to_milli_i64(),
            source_clip.right.to_milli_i64(),
            source_clip.bottom.to_milli_i64(),
            target_width.to_milli_i64(),
            target_height.to_milli_i64(),
        );
        if let Some(name) = self.image_name_map.get(&image_key) {
            let crop = self.image_crop_map.get(&image_key).copied().flatten();
            return Ok(Some((name.clone(), crop)));
        }

        let t_decode = Timer::now();
        let loaded = load_image_variant(source, source_clip, target_width, target_height);
        if let Some(perf) = self.perf.as_deref() {
            perf.log_span_ms(
                "image.decode.crop",
                None,
                t_decode.elapsed().as_secs_f64() * 1000.0,
            );
            if let Some(loaded) = &loaded {
                let source_pixels = loaded
                    .crop
                    .map(|crop| {
                        u64::from(crop.source_width).saturating_mul(u64::from(crop.source_height))
                    })
                    .unwrap_or_else(|| {
                        u64::from(loaded.image.width).saturating_mul(u64::from(loaded.image.height))
                    });
                let embedded_pixels =
                    u64::from(loaded.image.width).saturating_mul(u64::from(loaded.image.height));
                perf.log_counts(
                    "image.decode.crop",
                    None,
                    &[
                        ("source_pixels", source_pixels),
                        ("embedded_pixels", embedded_pixels),
                    ],
                );
            } else {
                perf.log_counts("image.decode.crop", None, &[("missing", 1)]);
            }
        }

        let Some(loaded) = loaded else {
            if let Some(logger) = self.debug.as_deref() {
                let json = format!(
                    "{{\"type\":\"pdf.image.missing\",\"source\":{}}}",
                    json_escape(source),
                );
                logger.log_json(&json);
            }
            return Ok(None);
        };
        let crop = loaded.crop;
        let Some(name) = self.ensure_image_data(&image_key, loaded.image)? else {
            return Ok(None);
        };
        self.image_crop_map.insert(image_key, crop);
        Ok(Some((name, crop)))
    }

    fn ensure_image_data(&mut self, source: &str, image: ImageData) -> io::Result<Option<String>> {
        if let Some(name) = self.image_name_map.get(source) {
            return Ok(Some(name.clone()));
        }

        let hash = hash_image(&image);
        if self.options.reuse_xobjects {
            if let Some((name, _obj_id)) = self.image_content_map.get(&hash) {
                self.image_name_map.insert(source.to_string(), name.clone());
                return Ok(Some(name.clone()));
            }
        }

        let smask_id = image.alpha.as_ref().map(|_| self.alloc_ids(1));
        let obj_id = self.alloc_ids(1);
        let name = format!("Im{}", self.next_image_index);
        self.next_image_index += 1;

        self.image_bytes_total += image.data.len();
        if let Some(alpha) = &image.alpha {
            self.image_bytes_total += alpha.data.len();
        }
        if let (Some(alpha), Some(mask_id)) = (image.alpha.as_ref(), smask_id) {
            self.write_image_smask_stream_object(mask_id, alpha)?;
        }
        self.write_image_stream_object(obj_id, &image, smask_id)?;
        self.image_resources.push((name.clone(), obj_id));
        self.image_name_map.insert(source.to_string(), name.clone());
        if self.options.reuse_xobjects {
            self.image_content_map.insert(hash, (name.clone(), obj_id));
        }
        Ok(Some(name))
    }

    /// A display-list declaration can replace an earlier document's local
    /// resource name. Invalidate only that alias; content-addressed resources
    /// remain reusable when the newly rendered definition is identical.
    fn declare_form_definition(
        &mut self,
        resource_id: &str,
        width: Pt,
        height: Pt,
        commands: &[Command],
        isolated: bool,
    ) {
        let replaced = self
            .form_definition_map
            .insert(resource_id.to_owned(), (width, height, commands.to_vec()))
            .is_some();
        self.form_isolated_map
            .insert(resource_id.to_owned(), isolated);
        self.form_name_map.remove(resource_id);
        self.form_size_map.remove(resource_id);
        if replaced {
            let prefix = format!("{resource_id}#filter-offset:");
            self.form_name_map
                .retain(|key, _| !key.starts_with(&prefix));
            self.form_size_map
                .retain(|key, _| !key.starts_with(&prefix));
            // Flattened tiles refer to local form names (including descendant
            // forms). Those names no longer identify immutable source paint.
            self.masked_form_raster_cache.clear();
            self.mask_coverage_raster_cache.clear();
            self.mask_coverage_gs_map.clear();
        }
    }

    fn register_form_definition(
        &mut self,
        resource_id: &str,
        width: Pt,
        height: Pt,
        commands: &[Command],
        isolated: bool,
    ) {
        self.form_definition_map
            .entry(resource_id.to_string())
            .or_insert_with(|| (width, height, commands.to_vec()));
        self.form_isolated_map
            .entry(resource_id.to_string())
            .or_insert(isolated);
    }

    fn ensure_registered_form(&mut self, resource_id: &str) -> io::Result<Option<String>> {
        let Some((width, height, commands)) = self.form_definition_map.get(resource_id).cloned()
        else {
            return Ok(None);
        };
        let isolated = self
            .form_isolated_map
            .get(resource_id)
            .copied()
            .unwrap_or(false);
        self.ensure_form(resource_id, width, height, &commands, isolated)
    }

    fn ensure_registered_form_with_filter_offset(
        &mut self,
        resource_id: &str,
        filter_raster_offset: (Pt, Pt),
    ) -> io::Result<Option<String>> {
        let Some((width, height, commands)) = self.form_definition_map.get(resource_id).cloned()
        else {
            return Ok(None);
        };
        let isolated = self
            .form_isolated_map
            .get(resource_id)
            .copied()
            .unwrap_or(false);
        let specialized_id = format!(
            "{resource_id}#filter-offset:{}:{}",
            filter_raster_offset.0.to_milli_i64(),
            filter_raster_offset.1.to_milli_i64(),
        );
        self.ensure_form_with_filter_offset(
            &specialized_id,
            width,
            height,
            &commands,
            isolated,
            Some(filter_raster_offset),
        )
    }

    fn ensure_form(
        &mut self,
        resource_id: &str,
        width: Pt,
        height: Pt,
        commands: &[Command],
        isolated: bool,
    ) -> io::Result<Option<String>> {
        self.ensure_form_with_filter_offset(resource_id, width, height, commands, isolated, None)
    }

    fn ensure_form_with_filter_offset(
        &mut self,
        resource_id: &str,
        width: Pt,
        height: Pt,
        commands: &[Command],
        isolated: bool,
        filter_raster_offset: Option<(Pt, Pt)>,
    ) -> io::Result<Option<String>> {
        self.register_form_definition(resource_id, width, height, commands, isolated);
        if let Some(name) = self.form_name_map.get(resource_id) {
            return Ok(Some(name.clone()));
        }

        let content = self.render_commands_with_filter_offset(
            commands,
            height,
            None,
            filter_raster_offset,
            &[],
            None,
            None,
        )?;
        let mut hash_input = Vec::with_capacity(content.len() + 1);
        hash_input.push(u8::from(isolated));
        hash_input.extend_from_slice(content.as_bytes());
        let hash = hash_bytes(&hash_input);
        if self.options.reuse_xobjects {
            if let Some((name, _obj_id)) = self.form_content_map.get(&hash) {
                self.form_name_map
                    .insert(resource_id.to_string(), name.clone());
                self.form_size_map
                    .insert(resource_id.to_string(), Size { width, height });
                return Ok(Some(name.clone()));
            }
        }

        let obj_id = self.alloc_ids(1);
        let name = format!("Fm{}", self.next_form_index);
        self.next_form_index += 1;

        let group = if isolated {
            " /Group << /S /Transparency /I true /K false >>"
        } else {
            ""
        };
        let dict = format!(
            "/Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {} {}] /Resources {} 0 R{}",
            fmt_pt(width),
            fmt_pt(height),
            PDF_RESOURCES_ID,
            group,
        );

        self.write_content_stream_object(obj_id, &dict, content.as_bytes())?;
        self.form_resources.push((name.clone(), obj_id));
        self.form_name_map
            .insert(resource_id.to_string(), name.clone());
        self.form_size_map
            .insert(resource_id.to_string(), Size { width, height });
        if self.options.reuse_xobjects {
            self.form_content_map.insert(hash, (name.clone(), obj_id));
        }

        Ok(Some(name))
    }

    fn ensure_extgstate(&mut self, key: (u16, u16)) -> io::Result<Option<String>> {
        if let Some(name) = self.gs_name_map.get(&key) {
            return Ok(Some(name.clone()));
        }

        let (f, s) = key;
        let obj_id = self.alloc_ids(1);
        let name = format!("GS{}", self.next_gs_index);
        self.next_gs_index += 1;

        let ca = (f as f32) / 1000.0;
        let ca_stroke = (s as f32) / 1000.0;
        let obj = format!(
            "<< /Type /ExtGState /ca {} /CA {} >>",
            fmt(ca),
            fmt(ca_stroke)
        );
        self.write_object(obj_id, &obj)?;
        self.gs_resources.push((name.clone(), obj_id));
        self.gs_name_map.insert(key, name.clone());
        Ok(Some(name))
    }

    fn ensure_blend_extgstate(&mut self, mode: MixBlendMode) -> io::Result<Option<String>> {
        if matches!(mode, MixBlendMode::Normal) {
            return Ok(None);
        }
        if let Some(name) = self.gs_blend_name_map.get(&mode) {
            return Ok(Some(name.clone()));
        }

        let obj_id = self.alloc_ids(1);
        let name = format!("GS{}", self.next_gs_index);
        self.next_gs_index += 1;
        let blend = match mode {
            MixBlendMode::Normal => "Normal",
            MixBlendMode::Multiply => "Multiply",
            MixBlendMode::Screen => "Screen",
            MixBlendMode::Overlay => "Overlay",
            MixBlendMode::Darken => "Darken",
            MixBlendMode::Lighten => "Lighten",
            MixBlendMode::ColorDodge => "ColorDodge",
            MixBlendMode::ColorBurn => "ColorBurn",
            MixBlendMode::HardLight => "HardLight",
            MixBlendMode::SoftLight => "SoftLight",
            MixBlendMode::Difference => "Difference",
            MixBlendMode::Exclusion => "Exclusion",
            MixBlendMode::Hue => "Hue",
            MixBlendMode::Saturation => "Saturation",
            MixBlendMode::Color => "Color",
            MixBlendMode::Luminosity => "Luminosity",
            // PDF 1.7 has no standard additive plus-lighter blend mode.
            // Keep generated PDFs valid while the raster path provides the
            // deterministic plus-lighter oracle used by fixture validation.
            MixBlendMode::PlusLighter => "Lighten",
            // PDF 1.7 has no standard plus-darker/linear-burn blend mode.
            // Keep generated PDFs valid while raster output remains canonical.
            MixBlendMode::PlusDarker => "Darken",
        };
        let obj = format!("<< /Type /ExtGState /BM /{} >>", blend);
        self.write_object(obj_id, &obj)?;
        self.gs_resources.push((name.clone(), obj_id));
        self.gs_blend_name_map.insert(mode, name.clone());
        Ok(Some(name))
    }

    fn ensure_mask_coverage_extgstate(
        &mut self,
        cache_key: &str,
        raster: &crate::raster::MaskCoverageRaster,
        form_width: Pt,
        form_height: Pt,
        hard_sample_rows: bool,
    ) -> io::Result<Option<String>> {
        if let Some(name) = self.mask_coverage_gs_map.get(cache_key) {
            return Ok(Some(name.clone()));
        }

        let image_key = format!(
            "__fullbleed_mask_coverage_{:016x}_{}x{}",
            hash_bytes(&raster.coverage),
            raster.pixel_width,
            raster.pixel_height,
        );
        let image = ImageData {
            width: raster.pixel_width,
            height: raster.pixel_height,
            color_space: ImageColorSpace::Gray,
            bits_per_component: 8,
            filter: "/FlateDecode",
            png_predictor: false,
            decode: None,
            data: flate_compress(&raster.coverage),
            alpha: None,
        };
        let Some(image_name) = self.ensure_image_data(&image_key, image)? else {
            return Ok(None);
        };
        let Some(image_id) = self
            .image_resources
            .iter()
            .find_map(|(name, id)| (name == &image_name).then_some(*id))
        else {
            return Ok(None);
        };

        let mask_form_id = self.alloc_ids(1);
        let mask_dict = format!(
            "/Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {} {}] /Resources << /XObject << /{} {} 0 R >> >> /Group << /S /Transparency /CS /DeviceGray /I true /K false >>",
            fmt_pt(form_width),
            fmt_pt(form_height),
            image_name,
            image_id,
        );
        // Preserve the coverage kernel's native 300-DPI pixel grid. Stretching
        // a rounded raster dimension back to an exact fractional-point form
        // size introduces a second resampling phase (notably at 130/140 CSS px
        // heights). Align the top-left origins and let the form BBox clip the
        // sub-pixel excess or supply the sub-pixel transparent remainder.
        let points_per_pixel = 72.0 / PDF_FILTER_RASTER_DPI as f32;
        let raster_width = Pt::from_f32(raster.pixel_width as f32 * points_per_pixel);
        let raster_height = Pt::from_f32(
            (raster.pixel_height as f32 - if hard_sample_rows { 0.5 } else { 0.0 })
                * points_per_pixel,
        );
        let raster_y = if hard_sample_rows {
            // A half-row contraction makes PDF hard-stop masks sample one
            // cached shader row per output row instead of averaging adjacent
            // binary rows. Keep the contraction bottom-aligned; the analytic
            // half-pixel shader phase then matches the browser lattice.
            Pt::ZERO
        } else {
            form_height - raster_height
        };
        let mask_content = format!(
            "q\n{} 0 0 {} 0 {} cm\n/{} Do\nQ\n",
            fmt_pt(raster_width),
            fmt_pt(raster_height),
            fmt_pt(raster_y),
            image_name,
        );
        self.write_content_stream_object(mask_form_id, &mask_dict, mask_content.as_bytes())?;

        let gs_id = self.alloc_ids(1);
        let gs_name = format!("GS{}", self.next_gs_index);
        self.next_gs_index += 1;
        self.write_object(
            gs_id,
            &format!(
                "<< /Type /ExtGState /SMask << /S /Luminosity /G {} 0 R /BC [0] >> /AIS false >>",
                mask_form_id
            ),
        )?;
        self.gs_resources.push((gs_name.clone(), gs_id));
        self.mask_coverage_gs_map
            .insert(cache_key.to_string(), gs_name.clone());
        Ok(Some(gs_name))
    }

    fn ensure_vector_mask_extgstate(
        &mut self,
        cache_key: &str,
        commands: &[Command],
        command_width: Pt,
        command_height: Pt,
        form_width: Pt,
        form_height: Pt,
    ) -> io::Result<Option<String>> {
        if let Some(name) = self.mask_coverage_gs_map.get(cache_key) {
            return Ok(Some(name.clone()));
        }
        if command_width <= Pt::ZERO
            || command_height <= Pt::ZERO
            || form_width <= Pt::ZERO
            || form_height <= Pt::ZERO
        {
            return Ok(None);
        }

        // Compile the immutable alpha shader directly into a grayscale vector
        // transparency group. The source form remains a reusable vector XObject,
        // while only unsupported/composited mask programs fall back to a cached
        // coverage bitmap.
        let content = self.render_commands(commands, command_height, None)?;
        let sx = form_width.to_f32() / command_width.to_f32();
        let sy = form_height.to_f32() / command_height.to_f32();
        let content = if (sx - 1.0).abs() <= 1.0e-6 && (sy - 1.0).abs() <= 1.0e-6 {
            content
        } else {
            format!("q\n{} 0 0 {} 0 0 cm\n{}Q\n", fmt(sx), fmt(sy), content)
        };

        let mask_form_id = self.alloc_ids(1);
        let mask_dict = format!(
            "/Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {} {}] /Resources {} 0 R /Group << /S /Transparency /CS /DeviceRGB /I true /K false >>",
            fmt_pt(form_width),
            fmt_pt(form_height),
            PDF_RESOURCES_ID,
        );
        self.write_content_stream_object(mask_form_id, &mask_dict, content.as_bytes())?;

        let gs_id = self.alloc_ids(1);
        let gs_name = format!("GS{}", self.next_gs_index);
        self.next_gs_index += 1;
        self.write_object(
            gs_id,
            &format!(
                "<< /Type /ExtGState /SMask << /S /Luminosity /G {} 0 R /BC [0 0 0] >> /AIS false >>",
                mask_form_id
            ),
        )?;
        self.gs_resources.push((gs_name.clone(), gs_id));
        self.mask_coverage_gs_map
            .insert(cache_key.to_string(), gs_name.clone());
        Ok(Some(gs_name))
    }

    fn append_conic_shading(
        &mut self,
        out: &mut String,
        shading: &Shading,
        page_height: Pt,
    ) -> io::Result<()> {
        let Shading::Conic {
            center_x,
            center_y,
            radius,
            start_angle_deg,
            stops,
            hard_stops,
        } = shading
        else {
            return Ok(());
        };
        if stops.len() < 2 || *radius <= 0.0 {
            return Ok(());
        }

        let center_y = page_height.to_f32() - *center_y;
        // The IR radius reaches the farthest point in the CSS paint box. PDF
        // lowers a conic shader to triangles, whose outer edge is a chord: a
        // wide wedge at that radius can therefore cut back through the box.
        // Extend the rays well past the clip so every tessellated chord stays
        // outside the authored paint area. The surrounding background clip
        // still bounds all emitted pixels.
        let coverage_radius = *radius * 4.0;
        let append_wedge = |this: &mut Self,
                            out: &mut String,
                            start: f32,
                            end: f32,
                            stop: ShadingStop|
         -> io::Result<()> {
            if stop.alpha <= 1.0e-6 || end - start <= 1.0e-7 {
                return Ok(());
            }
            let opacity =
                ((stop.alpha.clamp(0.0, 1.0) * 1000.0).round() as i32).clamp(0, 1000) as u16;
            let gs = this.ensure_extgstate((opacity, opacity))?;
            let angle0 = (*start_angle_deg + start * 360.0).to_radians();
            let angle1 = (*start_angle_deg + end * 360.0).to_radians();
            let p0x = *center_x + angle0.sin() * coverage_radius;
            let p0y = center_y + angle0.cos() * coverage_radius;
            let p1x = *center_x + angle1.sin() * coverage_radius;
            let p1y = center_y + angle1.cos() * coverage_radius;
            out.push_str(&color_to_pdf_fill(stop.color, this.options.color_space));
            if let Some(gs) = gs {
                out.push_str(&format!("/{} gs\n", gs));
            }
            out.push_str(&format!(
                "{} {} m\n{} {} l\n{} {} l\nh\nf\n",
                fmt(*center_x),
                fmt(center_y),
                fmt(p0x),
                fmt(p0y),
                fmt(p1x),
                fmt(p1y),
            ));
            Ok(())
        };
        let append_sector = |this: &mut Self,
                             out: &mut String,
                             start: f32,
                             end: f32,
                             stop: ShadingStop,
                             pieces: usize|
         -> io::Result<()> {
            if stop.alpha <= 1.0e-6 || end - start <= 1.0e-7 {
                return Ok(());
            }
            let opacity =
                ((stop.alpha.clamp(0.0, 1.0) * 1000.0).round() as i32).clamp(0, 1000) as u16;
            let gs = this.ensure_extgstate((opacity, opacity))?;
            out.push_str(&color_to_pdf_fill(stop.color, this.options.color_space));
            if let Some(gs) = gs {
                out.push_str(&format!("/{} gs\n", gs));
            }
            out.push_str(&format!("{} {} m\n", fmt(*center_x), fmt(center_y)));
            for edge in 0..=pieces {
                let position = start + (end - start) * edge as f32 / pieces as f32;
                let angle = (*start_angle_deg + position * 360.0).to_radians();
                let px = *center_x + angle.sin() * coverage_radius;
                let py = center_y + angle.cos() * coverage_radius;
                out.push_str(&format!("{} {} l\n", fmt(px), fmt(py)));
            }
            out.push_str("h\nf\n");
            Ok(())
        };

        out.push_str("q\n");
        if *hard_stops {
            const BOUNDARY_PHASE: f32 = 1.0e-5;
            const MAX_HARD_WEDGE_TURN: f32 = 0.125;
            for pair in stops.windows(2) {
                if pair[1].offset - pair[0].offset <= 1.0e-6 {
                    continue;
                }
                let start = if pair[0].offset <= 0.0 {
                    0.0
                } else {
                    pair[0].offset + BOUNDARY_PHASE
                };
                let end = if pair[1].offset >= 1.0 {
                    1.0
                } else {
                    pair[1].offset + BOUNDARY_PHASE
                };
                // Preserve one compact conic command in the compiled IR, but
                // tessellate each broad constant-colour sector into one path
                // at PDF emission. One triangle cannot represent a sector
                // wider than 180deg, and even a 90deg chord can expose clipped
                // box corners. A single multi-vertex path also avoids internal
                // antialias seams between same-colour triangles.
                let band_span = pair[1].offset - pair[0].offset;
                let pieces = (band_span / MAX_HARD_WEDGE_TURN).ceil().max(1.0) as usize;
                append_sector(self, out, start, end, pair[0], pieces)?;
            }
        } else {
            let steps = ((*radius * std::f32::consts::TAU) / 2.0)
                .round()
                .clamp(128.0, 720.0) as usize;
            let overlap = 0.4 / steps as f32;
            for index in 0..steps {
                let start = index as f32 / steps as f32;
                let end = (index + 1) as f32 / steps as f32;
                let sample = sample_shading_stop(stops, (start + end) * 0.5);
                append_wedge(self, out, start - overlap, end + overlap, sample)?;
            }
        }
        out.push_str("Q\n");
        Ok(())
    }

    fn ensure_shading(
        &mut self,
        key: u64,
        shading: &Shading,
        page_height: Pt,
    ) -> io::Result<Option<(String, Option<String>)>> {
        if let Some(name) = self.shading_name_map.get(&key) {
            return Ok(Some((
                name.clone(),
                self.shading_alpha_gs_map.get(&key).cloned(),
            )));
        }

        let name = format!("Sh{}", self.next_shading_index);
        self.next_shading_index += 1;

        let has_alpha = shading_stops(shading)
            .iter()
            .any(|stop| stop.alpha < 1.0 - f32::EPSILON);
        let color_shading = if has_alpha {
            premultiplied_color_shading(shading)
        } else {
            shading.clone()
        };

        let start_id = self.next_id;
        let (objs, sh_obj_id, new_next) = shading_to_objects(
            &color_shading,
            start_id,
            page_height,
            self.options.color_space,
        );
        self.next_id = new_next;
        self.ensure_offsets_len(self.next_id);

        for (i, obj) in objs.iter().enumerate() {
            self.write_object(start_id + i, obj)?;
        }

        self.shading_resources.push((name.clone(), sh_obj_id));
        self.shading_name_map.insert(key, name.clone());

        let alpha_gs = if has_alpha {
            let alpha_shading = alpha_only_shading(shading);
            let alpha_start_id = self.next_id;
            let (alpha_objs, alpha_shading_id, alpha_next_id) =
                shading_to_objects(&alpha_shading, alpha_start_id, page_height, ColorSpace::Rgb);
            self.next_id = alpha_next_id;
            self.ensure_offsets_len(self.next_id);
            for (i, obj) in alpha_objs.iter().enumerate() {
                self.write_object(alpha_start_id + i, obj)?;
            }

            let mask_form_id = self.alloc_ids(1);
            let mask_dict = format!(
                "/Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {} {}] /Resources << /Shading << /MaskSh {} 0 R >> >> /Group << /S /Transparency /CS /DeviceRGB /I true /K false >>",
                fmt_pt(self.page_size.width),
                fmt_pt(page_height),
                alpha_shading_id,
            );
            self.write_stream_object_bytes(mask_form_id, &mask_dict, b"/MaskSh sh\n")?;

            let gs_id = self.alloc_ids(1);
            let gs_name = format!("GS{}", self.next_gs_index);
            self.next_gs_index += 1;
            self.write_object(
                gs_id,
                &format!(
                    "<< /Type /ExtGState /SMask << /S /Luminosity /G {} 0 R /BC [0 0 0] >> /AIS false >>",
                    mask_form_id
                ),
            )?;
            self.gs_resources.push((gs_name.clone(), gs_id));
            self.shading_alpha_gs_map.insert(key, gs_name.clone());
            Some(gs_name)
        } else {
            None
        };

        Ok(Some((name, alpha_gs)))
    }

    fn cached_text_shape(
        &mut self,
        font_key: &str,
        font_size: Pt,
        text: &str,
    ) -> Option<(&ShapedText, &mut GlyphSources)> {
        if !self.options.shape_text {
            return None;
        }
        let key = tj_cache_key(font_key, font_size, text);
        if !self.shaped_cache.contains_key(&key) {
            let shaped = {
                let font_state = self.fonts.get_mut(font_key)?;
                let font_data = font_state.font_data?;
                let shaped = shape_text_native(font_data, text)?;
                font_state.glyph_map.include(&shaped);
                shaped
            };
            self.shaped_cache.insert(key.clone(), shaped);
        }
        Some((
            self.shaped_cache.get(&key)?,
            &mut self.fonts.get_mut(font_key)?.glyph_map,
        ))
    }

    fn encode_cid_hex_fallback(&mut self, font_key: &str, font_name: &str, text: &str) -> String {
        let (_, text) = crate::text_shape::decode_shape_options(text);
        let mut out = String::new();
        out.push('<');
        if let Some(registry) = self.registry {
            for ch in text.chars() {
                let gid = registry.map_glyph_id_for_char(font_name, ch);
                if gid != 0 {
                    if let Some(font_state) = self.fonts.get_mut(font_key) {
                        font_state
                            .glyph_map
                            .direct
                            .entry(gid)
                            .or_insert_with(|| ch.to_string());
                    }
                }
                out.push_str(&format!("{:04X}", gid));
            }
        } else {
            for _ in text.chars() {
                out.push_str("0000");
            }
        }
        out.push('>');
        out
    }
}

fn normalize_font_key(name: &str) -> String {
    name.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_ascii_lowercase()
}

fn is_base14_font(name: &str) -> bool {
    let n = name
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_ascii_lowercase();
    matches!(
        n.as_str(),
        "courier"
            | "courier-bold"
            | "courier-oblique"
            | "courier-boldoblique"
            | "helvetica"
            | "helvetica-bold"
            | "helvetica-oblique"
            | "helvetica-boldoblique"
            | "times-roman"
            | "times-bold"
            | "times-italic"
            | "times-bolditalic"
            | "symbol"
            | "zapfdingbats"
    )
}

fn is_pdf_direction_wrapper(codepoint: u32) -> bool {
    matches!(codepoint, 0x202a..=0x202e | 0x2066..=0x2069)
}

fn shaped_glyph_unicode_map(
    text: &str,
    glyphs: &[crate::text_shape::ShapedGlyph],
    components: &mut BTreeMap<u16, String>,
    spellings: &mut indic::Spellings,
) -> BTreeMap<u16, String> {
    let mut clusters: BTreeMap<usize, Vec<&crate::text_shape::ShapedGlyph>> = BTreeMap::new();
    for glyph in glyphs {
        if !is_pdf_direction_wrapper(glyph.codepoint) {
            clusters
                .entry(glyph.cluster as usize)
                .or_default()
                .push(glyph);
        }
    }
    let boundaries: Vec<usize> = clusters.keys().copied().chain([text.len()]).collect();
    let mut map = BTreeMap::new();
    for (index, (start, cluster)) in clusters.iter_mut().enumerate() {
        let Some(source) = text.get(*start..boundaries[index + 1]) else {
            continue;
        };
        let mut remaining: Vec<char> = source
            .chars()
            // Direction wrappers are paint implementation details. Preserve
            // authored joiners and variation selectors in their source cluster.
            .filter(|ch| !is_pdf_direction_wrapper(*ch as u32))
            .collect();
        if remaining
            .iter()
            .any(|ch| matches!(*ch as u32, 0x0900..=0x097f))
        {
            // Use source offsets rather than combining classes. A pre-base
            // vowel can have class zero and a ligature can consume multiple
            // scalars. Its source ends at the next surviving input offset.
            cluster.sort_by_key(|g| g.source_offset);
            let mut end = boundaries[index + 1];
            for (i, glyph) in cluster.iter().enumerate().rev() {
                if glyph.glyph_id == 0 {
                    continue;
                }
                // A reph can fuse with a later vowel. No glyph then
                // starts at the original ra, so keep it on the first
                // surviving source in this syllable.
                let offset = if i == 0 {
                    *start
                } else {
                    glyph.source_offset as usize
                };
                // One-to-many substitutions have a shared input offset.
                // Do not claim any of their parts as a direct mapping.
                if glyph.source_offset as usize == end
                    || (i > 0 && cluster[i - 1].source_offset == glyph.source_offset)
                {
                    components.entry(glyph.glyph_id).or_insert_with(|| {
                        char::from_u32(glyph.codepoint)
                            .unwrap_or('\u{fffd}')
                            .to_string()
                    });
                } else if let Some(value) = text.get(offset..end) {
                    let value: String = value
                        .chars()
                        .filter(|ch| !is_pdf_direction_wrapper(*ch as u32))
                        .collect();
                    if spellings.glyph_count > 0 && !value.is_empty() {
                        spellings
                            .by_offset
                            .insert(glyph.source_offset, value.clone());
                    }
                    map.entry(glyph.glyph_id).or_insert(value);
                }
                end = offset;
            }
            continue;
        }

        // Marks share the base's cluster for shaping and positioning. Mapping
        // every mark to that entire cluster duplicates the base on copy/paste.
        // Reserve matching mark scalars for their own glyph before assigning
        // the remaining source to the base or ligature.
        let mut mark_sources = BTreeMap::new();
        for glyph in cluster.iter() {
            if crate::unicode_data::combining_class(glyph.codepoint) == 0 {
                continue;
            }
            if let Some(position) = remaining
                .iter()
                .position(|ch| *ch as u32 == glyph.codepoint)
            {
                mark_sources.insert(glyph.glyph_id, remaining.remove(position).to_string());
            }
        }
        let base_source: String = remaining.into_iter().collect();
        for glyph in cluster.iter() {
            if glyph.glyph_id == 0 {
                continue;
            }
            let source = mark_sources.get(&glyph.glyph_id).unwrap_or(&base_source);
            if !source.is_empty() {
                map.entry(glyph.glyph_id).or_insert_with(|| source.clone());
            }
        }
    }
    map
}

enum TextPaintOp {
    Glyph(u16),
    Adjust(i64),
}

fn visit_shaped_tj(
    glyphs: &[crate::text_shape::ShapedGlyph],
    default_advances: &[i32],
    units_per_em: u16,
    mut visit: impl FnMut(TextPaintOp),
) {
    for (glyph, advance) in glyphs.iter().zip(default_advances) {
        if glyph.glyph_id == 0 {
            continue;
        }
        if glyph.x_offset != 0 {
            visit(TextPaintOp::Adjust(font_units_fixed(
                -i64::from(glyph.x_offset),
                units_per_em,
            )));
        }
        visit(TextPaintOp::Glyph(glyph.glyph_id));
        let adjust = i64::from(*advance) + i64::from(glyph.x_offset) - i64::from(glyph.x_advance);
        if adjust != 0 {
            visit(TextPaintOp::Adjust(font_units_fixed(adjust, units_per_em)));
        }
    }
}

fn cid_glyph_width(registry: &FontRegistry, font: &crate::font::RegisteredFont, gid: u16) -> i64 {
    registry
        .glyph_advance_units(&font.name, gid)
        .map(|(advance, units_per_em)| font_units_fixed(i64::from(advance), units_per_em))
        .unwrap_or_else(|| i64::from(font.metrics.missing_width) * 100_000)
}

pub(crate) struct TextPaintGlyph {
    pub gid: u16,
    pub x: i64,
}

pub(crate) struct TextPaintPlan {
    pub font: String,
    pub glyphs: Vec<TextPaintGlyph>,
}

/// Actual encoded text positions, including the writer's rounded TJ operations
/// and /W widths. This deliberately does not substitute ideal shaping advances
/// or a preview font for an unembedded standard font.
pub(crate) fn text_paint_plan(
    registry: &FontRegistry,
    options: &PdfOptions,
    name: &str,
    text: &str,
) -> Result<TextPaintPlan, &'static str> {
    let name = name.trim().trim_matches('"').trim_matches('\'');
    let font = registry.resolve(name).ok_or("unresolved_paint_font")?;
    let (_, encoding, _) = stream_font_selection(Some(registry), options, &font.name)
        .map_err(|_| "unresolved_paint_font")?;
    if encoding != FontEncoding::IdentityH {
        return Err("unsupported_paint_font_encoding");
    }
    let mut plan = TextPaintPlan {
        font: font.name.clone(),
        glyphs: Vec::new(),
    };
    let mut pen = Some(0_i64);
    let mut missing = false;
    let mut visit = |op| {
        let Some(x) = pen else {
            return;
        };
        match op {
            TextPaintOp::Adjust(value) => pen = x.checked_sub(value),
            TextPaintOp::Glyph(gid) => {
                // CID zero uses the PDF default width and may paint .notdef.
                // Reject it instead of treating missing text as whitespace.
                missing |= gid == 0;
                plan.glyphs.push(TextPaintGlyph { gid, x });
                pen = x.checked_add(cid_glyph_width(registry, font, gid));
            }
        }
    };
    if let Some(shaped) = options
        .shape_text
        .then(|| shape_text_native(&font.data, text))
        .flatten()
    {
        visit_shaped_tj(
            &shaped.glyphs,
            &shaped.default_advances,
            shaped.units_per_em,
            &mut visit,
        );
    } else {
        let (_, clean) = crate::text_shape::decode_shape_options(text);
        for ch in clean.chars() {
            visit(TextPaintOp::Glyph(
                registry.map_glyph_id_for_char(&font.name, ch),
            ));
        }
    }
    if missing {
        return Err("missing_paint_glyph");
    }
    if pen.is_none() {
        return Err("text_position_overflow");
    }
    Ok(plan)
}

fn shape_text_native(font_data: &[u8], text: &str) -> Option<ShapedText> {
    let (_, clean_text) = crate::text_shape::decode_shape_options(text);
    let face = SfntFace::parse(font_data, 0).ok()?;
    let mut shaped = crate::text_shape::shape(font_data, text)?;
    let devanagari = shaped
        .glyphs
        .iter()
        .any(|g| matches!(g.codepoint, 0x0900..=0x097f | 0xa8e0..=0xa8ff));
    // Default ignorables are zero-advance space glyphs in the shaper.
    // Painting them would assign a joiner to the ordinary space CID.
    // ActualText retains them even when they have no ink.
    shaped.glyphs.retain(|g| {
        !is_pdf_direction_wrapper(g.codepoint)
            && !(devanagari && matches!(g.codepoint, 0x200c | 0x200d) && g.x_advance == 0)
    });
    let units_per_em = shaped.units_per_em.max(1);
    if shaped.glyphs.is_empty() {
        return None;
    }
    let mut spellings = indic::Spellings::default();
    if devanagari && face.has_true_type_outlines() {
        indic::recompose(&face, &mut shaped.glyphs);
        spellings.glyph_count = face.number_of_glyphs();
    }
    let source_glyphs: Arc<[crate::text_shape::ShapedGlyph]> = shaped.glyphs.clone().into();
    let default_advances: Arc<[i32]> = shaped
        .glyphs
        .iter()
        .map(|glyph| i32::from(face.glyph_hor_advance(GlyphId(glyph.glyph_id)).unwrap_or(0)))
        .collect::<Vec<_>>()
        .into();

    let mut components = BTreeMap::new();
    let glyph_map =
        shaped_glyph_unicode_map(clean_text, &shaped.glyphs, &mut components, &mut spellings);

    let commands = if devanagari {
        let logical: String = clean_text
            .chars()
            .filter(|ch| !is_pdf_direction_wrapper(*ch as u32))
            .collect();
        let mut pen = 0_i64;
        let mut positions = Vec::with_capacity(source_glyphs.len());
        for (index, glyph) in source_glyphs.iter().enumerate() {
            if glyph.glyph_id != 0 {
                positions.push((index, pen + i64::from(glyph.x_offset)));
                pen += i64::from(glyph.x_advance);
            }
        }
        if positions.is_empty() {
            return None;
        }
        // Reorder only within a cluster. In particular, preserve the visual
        // order of unrelated text if this is a mixed-direction run.
        for cluster in
            positions.chunk_by_mut(|a, b| source_glyphs[a.0].cluster == source_glyphs[b.0].cluster)
        {
            cluster.sort_by_key(|&(index, _)| source_glyphs[index].source_offset);
        }
        ShapedCommands::Devanagari {
            actual_text: Arc::from(pdf_text_string(&logical)),
            positions: positions.into(),
            components: Arc::new(components),
            spellings: Arc::new(spellings),
        }
    } else {
        let mut parts: Vec<String> = Vec::new();
        visit_shaped_tj(&source_glyphs, &default_advances, units_per_em, |op| {
            parts.push(match op {
                TextPaintOp::Glyph(gid) => format!("<{gid:04X}>"),
                TextPaintOp::Adjust(value) => format_fixed(value, 5),
            });
        });
        if parts.is_empty() {
            return None;
        }
        ShapedCommands::Array(Arc::from(format!("[{}] TJ\n", parts.join(" "))))
    };
    Some(ShapedText {
        commands,
        glyph_map: Arc::new(glyph_map),
        glyph_map_is_direct_ascii: false,
        units_per_em,
        glyphs: source_glyphs,
        default_advances,
    })
}

impl CompiledNumericFontShader {
    fn new(font_data: &[u8]) -> Option<Self> {
        let mut digit_glyphs = [0u16; 10];
        let mut digit_advances = [0i32; 10];
        let mut units_per_em = None;
        for (index, byte) in (b'0'..=b'9').enumerate() {
            let text = char::from(byte).to_string();
            let shaped = crate::text_shape::shape(font_data, &text)?;
            let [glyph] = shaped.glyphs.as_slice() else {
                return None;
            };
            if glyph.cluster != 0
                || glyph.x_offset != 0
                || glyph.y_offset != 0
                || glyph.y_advance != 0
            {
                return None;
            }
            if units_per_em.is_some_and(|value| value != shaped.units_per_em) {
                return None;
            }
            units_per_em = Some(shaped.units_per_em);
            digit_glyphs[index] = glyph.glyph_id;
            digit_advances[index] = glyph.x_advance;
        }
        Some(Self {
            data: Arc::from(font_data),
            units_per_em: units_per_em?.max(1),
            digit_glyphs,
            digit_advances,
            pair_shapes: (0..128 * 128)
                .map(|_| OnceLock::new())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        })
    }

    fn numeric_neighbor(byte: u8) -> bool {
        byte.is_ascii_digit()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b',' | b'$' | b'/' | b':' | b'+' | b'#'
            )
    }

    fn pair_shape(&self, left: u8, right: u8) -> Option<CompiledNumericPair> {
        if !left.is_ascii() || !right.is_ascii() {
            return None;
        }
        let key = usize::from(left) * 128 + usize::from(right);
        *self.pair_shapes[key].get_or_init(|| {
            let pair = [left, right];
            let text = std::str::from_utf8(&pair).ok()?;
            let shaped = crate::text_shape::shape(&self.data, text)?;
            let [first, second] = shaped.glyphs.as_slice() else {
                return None;
            };
            if shaped.units_per_em != self.units_per_em
                || first.cluster != 0
                || second.cluster != 1
                || first.x_offset != 0
                || first.y_offset != 0
                || first.y_advance != 0
                || second.x_offset != 0
                || second.y_offset != 0
                || second.y_advance != 0
            {
                return None;
            }
            let face = SfntFace::parse(&self.data, 0).ok()?;
            let first_default_advance =
                i32::from(face.glyph_hor_advance(GlyphId(first.glyph_id)).unwrap_or(0));
            Some(CompiledNumericPair {
                first_glyph: first.glyph_id,
                second_glyph: second.glyph_id,
                first_advance: first.x_advance,
                first_default_advance,
            })
        })
    }

    fn shape_variant(
        &self,
        prototype_text: &str,
        prototype: &ShapedText,
        text: &str,
    ) -> Option<ShapedText> {
        let prototype_bytes = prototype_text.as_bytes();
        let bytes = text.as_bytes();
        if prototype_bytes.len() != bytes.len()
            || !prototype_text.is_ascii()
            || !text.is_ascii()
            || prototype.units_per_em != self.units_per_em
            || prototype.glyphs.len() != bytes.len()
            || prototype.default_advances.len() != bytes.len()
        {
            return None;
        }
        let mut glyphs = prototype.glyphs.to_vec();
        let mut changed = false;
        for index in 0..bytes.len() {
            let old = prototype_bytes[index];
            let new = bytes[index];
            let glyph = &prototype.glyphs[index];
            if glyph.cluster as usize != index
                || glyph.x_offset != 0
                || glyph.y_offset != 0
                || glyph.y_advance != 0
            {
                return None;
            }
            if old == new {
                continue;
            }
            if !old.is_ascii_digit()
                || !new.is_ascii_digit()
                || index
                    .checked_sub(1)
                    .and_then(|previous| prototype_bytes.get(previous).copied())
                    .is_some_and(|neighbor| !Self::numeric_neighbor(neighbor))
                || prototype_bytes
                    .get(index + 1)
                    .copied()
                    .is_some_and(|neighbor| !Self::numeric_neighbor(neighbor))
            {
                return None;
            }
            let digit = usize::from(new - b'0');
            glyphs[index].glyph_id = self.digit_glyphs[digit];
            glyphs[index].x_advance = self.digit_advances[digit];
            changed = true;
        }
        if !changed {
            return None;
        }

        for index in 0..bytes.len().saturating_sub(1) {
            if prototype_bytes[index] == bytes[index]
                && prototype_bytes[index + 1] == bytes[index + 1]
            {
                continue;
            }
            let pair = self.pair_shape(bytes[index], bytes[index + 1])?;
            let first_matches = pair.first_glyph == glyphs[index].glyph_id;
            let second_matches = pair.second_glyph == glyphs[index + 1].glyph_id;
            let pair_has_no_adjustment = pair.first_advance == pair.first_default_advance;
            let default_advance = if prototype_bytes[index] == bytes[index] {
                prototype.default_advances[index]
            } else {
                self.digit_advances[usize::from(bytes[index] - b'0')]
            };
            if first_matches && (second_matches || pair_has_no_adjustment) {
                glyphs[index].x_advance = pair.first_advance;
            } else if !(pair_has_no_adjustment && glyphs[index].x_advance == default_advance) {
                return None;
            }
        }

        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut tj = String::with_capacity(bytes.len().saturating_mul(8).saturating_add(8));
        tj.push('[');
        for (index, glyph) in glyphs.iter().enumerate() {
            if index != 0 {
                tj.push(' ');
            }
            tj.push('<');
            for shift in [12u16, 8, 4, 0] {
                tj.push(char::from(
                    HEX[usize::from((glyph.glyph_id >> shift) & 0x0f)],
                ));
            }
            tj.push('>');
            let default_advance = if prototype_bytes[index] == bytes[index] {
                prototype.default_advances[index]
            } else {
                self.digit_advances[usize::from(bytes[index] - b'0')]
            };
            let adjustment = i64::from(default_advance) - i64::from(glyph.x_advance);
            if adjustment != 0 {
                tj.push(' ');
                tj.push_str(&format_font_units(adjustment, self.units_per_em));
            }
        }
        tj.push_str("] TJ\n");
        Some(ShapedText {
            commands: ShapedCommands::Array(Arc::from(tj)),
            glyph_map: Arc::new(BTreeMap::new()),
            glyph_map_is_direct_ascii: true,
            units_per_em: self.units_per_em,
            glyphs: glyphs.into(),
            default_advances: Arc::from([]),
        })
    }
}

impl CompiledFlowShapeCache {
    pub(crate) fn font_shader(
        &self,
        registry: &FontRegistry,
        font_name: &str,
    ) -> Option<Arc<CompiledNumericFontShader>> {
        let key = normalize_font_key(font_name);
        if let Some(shader) = self
            .fonts
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
        {
            return Some(shader.clone());
        }
        let font = registry.resolve(font_name)?;
        let shader = Arc::new(CompiledNumericFontShader::new(&font.data)?);
        let mut fonts = self
            .fonts
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(fonts.entry(key).or_insert(shader).clone())
    }

    fn shape(
        &self,
        registry: &FontRegistry,
        font_name: &str,
        prototype_text: &str,
        prototype: Option<&ShapedText>,
        numeric_shader: Option<&Arc<CompiledNumericFontShader>>,
        text: &str,
    ) -> Option<ShapedText> {
        if text == prototype_text {
            if let Some(prototype) = prototype {
                return Some(prototype.clone());
            }
        }
        let shader = numeric_shader
            .cloned()
            .or_else(|| self.font_shader(registry, font_name));
        if let Some(prototype) = prototype {
            if let Some(shaped) = shader
                .as_ref()
                .and_then(|shader| shader.shape_variant(prototype_text, prototype, text))
            {
                return Some(shaped);
            }
        }
        let font = registry.resolve(font_name)?;
        let key = format!("{}\0{text}", normalize_font_key(font_name));
        if let Some(shaped) = self
            .full_shapes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned()
        {
            return Some(shaped.as_ref().clone());
        }
        let shaped = shape_text_native(&font.data, text)?;
        let mut cache = self
            .full_shapes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.len() < 20_000 {
            cache.entry(key).or_insert_with(|| Arc::new(shaped.clone()));
        }
        Some(shaped)
    }
}

pub(crate) fn shape_compiled_flow_text(
    cache: &CompiledFlowShapeCache,
    registry: &FontRegistry,
    font_name: &str,
    prototype_text: &str,
    prototype: Option<&ShapedText>,
    numeric_shader: Option<&Arc<CompiledNumericFontShader>>,
    text: &str,
) -> Option<ShapedText> {
    cache.shape(
        registry,
        font_name,
        prototype_text,
        prototype,
        numeric_shader,
        text,
    )
}

pub(crate) fn shape_compiled_flow_cid_fallback(
    registry: &FontRegistry,
    font_name: &str,
    text: &str,
) -> ShapedText {
    let (_, clean_text) = crate::text_shape::decode_shape_options(text);
    let mut glyph_map = BTreeMap::new();
    let mut tj = String::with_capacity(clean_text.chars().count().saturating_mul(4) + 8);
    tj.push('<');
    for ch in clean_text.chars() {
        let gid = registry.map_glyph_id_for_char(font_name, ch);
        if gid != 0 {
            glyph_map.entry(gid).or_insert_with(|| ch.to_string());
        }
        use std::fmt::Write as _;
        let _ = write!(tj, "{gid:04X}");
    }
    tj.push_str("> Tj\n");
    ShapedText {
        commands: ShapedCommands::Array(Arc::from(tj)),
        glyph_map: Arc::new(glyph_map),
        glyph_map_is_direct_ascii: false,
        units_per_em: 1,
        glyphs: Arc::from([]),
        default_advances: Arc::from([]),
    }
}

pub(crate) fn shape_compiled_flow_prototype(
    cache: &CompiledFlowShapeCache,
    registry: &FontRegistry,
    font_name: &str,
    text: &str,
) -> Option<ShapedText> {
    cache.shape(registry, font_name, text, None, None, text)
}

#[allow(dead_code)]
pub fn document_to_pdf(document: &Document) -> io::Result<Vec<u8>> {
    document_to_pdf_with_registry(document, None)
}

#[allow(dead_code)]
pub fn document_to_pdf_with_metrics(
    document: &Document,
    mut metrics: Option<&mut DocumentMetrics>,
) -> io::Result<Vec<u8>> {
    let options = PdfOptions::default();
    document_to_pdf_with_metrics_and_registry(document, metrics.as_deref_mut(), None, &options)
}

pub(crate) fn document_to_pdf_with_registry(
    document: &Document,
    registry: Option<&FontRegistry>,
) -> io::Result<Vec<u8>> {
    let options = PdfOptions::default();
    document_to_pdf_with_metrics_and_registry(document, None, registry, &options)
}

pub(crate) fn document_to_pdf_with_metrics_and_registry(
    document: &Document,
    mut metrics: Option<&mut DocumentMetrics>,
    registry: Option<&FontRegistry>,
    options: &PdfOptions,
) -> io::Result<Vec<u8>> {
    document_to_pdf_with_metrics_and_registry_with_logs(
        document,
        metrics.as_deref_mut(),
        registry,
        options,
        None,
        None,
    )
}

pub(crate) fn document_to_pdf_with_metrics_and_registry_with_logs(
    document: &Document,
    mut metrics: Option<&mut DocumentMetrics>,
    registry: Option<&FontRegistry>,
    options: &PdfOptions,
    debug: Option<std::sync::Arc<crate::debug::DebugLogger>>,
    perf: Option<std::sync::Arc<PerfLogger>>,
) -> io::Result<Vec<u8>> {
    let mut bytes: Vec<u8> = Vec::new();
    let _ = document_to_pdf_with_metrics_and_registry_to_writer_with_logs(
        document,
        metrics.as_deref_mut(),
        registry,
        options,
        &mut bytes,
        debug,
        perf,
    )?;
    Ok(bytes)
}

#[allow(dead_code)]
pub(crate) fn document_to_pdf_with_metrics_and_registry_to_writer<W: Write>(
    document: &Document,
    metrics: Option<&mut DocumentMetrics>,
    registry: Option<&FontRegistry>,
    options: &PdfOptions,
    writer: &mut W,
) -> io::Result<usize> {
    document_to_pdf_with_metrics_and_registry_to_writer_with_logs(
        document, metrics, registry, options, writer, None, None,
    )
}

pub(crate) fn document_to_pdf_with_metrics_and_registry_to_writer_with_logs<W: Write>(
    document: &Document,
    mut metrics: Option<&mut DocumentMetrics>,
    registry: Option<&FontRegistry>,
    options: &PdfOptions,
    writer: &mut W,
    debug: Option<std::sync::Arc<crate::debug::DebugLogger>>,
    perf: Option<std::sync::Arc<PerfLogger>>,
) -> io::Result<usize> {
    let mut pdf_stream = PdfStreamWriter::new(
        writer,
        document.page_size,
        registry,
        options.clone(),
        debug,
        perf,
    )?;
    pdf_stream.add_document(0, document)?;
    let total_bytes = pdf_stream.finish()?;

    if let Some(metrics) = metrics.as_deref_mut() {
        metrics.total_bytes = total_bytes;
        for (page_index, content_bytes) in pdf_stream.page_content_bytes.iter().enumerate() {
            if metrics.pages.len() <= page_index {
                metrics
                    .pages
                    .resize_with(page_index + 1, PageMetrics::default);
            }
            let entry = &mut metrics.pages[page_index];
            if entry.page_number == 0 {
                entry.page_number = page_index + 1;
            }
            entry.content_bytes = *content_bytes;
        }
    }

    Ok(total_bytes)
}

fn collect_used_font_names_in_commands(commands: &[Command], names: &mut BTreeSet<String>) {
    let mut current_font = "Helvetica".to_string();
    for cmd in commands {
        match cmd {
            Command::SetFontName(name) => current_font = name.clone(),
            Command::DrawString { .. } | Command::DrawStringTransformed { .. } => {
                names.insert(current_font.clone());
            }
            Command::DefineForm {
                commands: form_commands,
                ..
            }
            | Command::DefineIsolatedForm {
                commands: form_commands,
                ..
            } => collect_used_font_names_in_commands(form_commands, names),
            _ => {}
        }
    }
}

fn collect_used_font_names(document: &Document) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for page in &document.pages {
        collect_used_font_names_in_commands(&page.commands, &mut names);
    }
    names
}

#[allow(dead_code)]
fn collect_font_names(document: &Document) -> Vec<String> {
    collect_used_font_names(document).into_iter().collect()
}

fn validate_profile_font_embedding(
    document: &Document,
    registry: Option<&FontRegistry>,
    options: &PdfOptions,
) -> io::Result<()> {
    if !options.pdf_profile.requires_embedded_fonts() {
        return Ok(());
    }
    let used_fonts = collect_used_font_names(document);
    if used_fonts.is_empty() {
        return Ok(());
    }
    let Some(registry) = registry else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} requires a font registry for embedded font resolution",
                options.pdf_profile.as_str()
            ),
        ));
    };
    for name in used_fonts {
        if registry.resolve(&name).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} requires embedded fonts; unresolved font '{}'. register an embeddable font asset.",
                    options.pdf_profile.as_str(),
                    name
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_profile_output_intent(options: &PdfOptions) -> io::Result<()> {
    if let Some(job) = &options.pdf_vt_job {
        if options.pdf_profile != PdfProfile::PdfVt1 {
            return Err(crate::pdf_vt::invalid(
                "pdf_vt_job requires the pdfvt1 profile",
            ));
        }
        job.validate()?;
    }
    if !options.pdf_profile.requires_output_intent() {
        return Ok(());
    }
    let Some(intent) = options.output_intent.as_ref() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} requires output_intent", options.pdf_profile.as_str()),
        ));
    };
    if intent.icc_profile.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} output intent ICC profile cannot be empty",
                options.pdf_profile.as_str()
            ),
        ));
    }
    if !matches!(intent.n_components, 1 | 3 | 4) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} output intent n_components must be one of 1, 3, or 4 (got {})",
                options.pdf_profile.as_str(),
                intent.n_components,
            ),
        ));
    }
    if intent.identifier.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} output intent identifier cannot be empty",
                options.pdf_profile.as_str()
            ),
        ));
    }
    if options.pdf_profile.uses_pdfx_page_boxes() {
        let invalid = |message: String| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "PDF_PROFILE_CONTRACT_VIOLATION: {}: {message}",
                    options.pdf_profile.as_str()
                ),
            )
        };
        let icc = crate::inspect_output_intent_icc(&intent.icc_profile)
            .map_err(|e| invalid(e.to_string()))?;
        if icc.components != intent.n_components {
            return Err(invalid(
                "output_intent components do not match the ICC color space".to_owned(),
            ));
        }
        if options
            .document_title
            .as_deref()
            .map_or(true, |title| title.trim().is_empty())
        {
            return Err(invalid("requires non-empty document title".to_owned()));
        }
        if options.document_title.as_ref().is_some_and(|title| {
            title.chars().any(|c| {
                (c < '\u{20}' && !matches!(c, '\t' | '\n' | '\r'))
                    || matches!(c, '\u{fffe}' | '\u{ffff}')
            })
        }) {
            return Err(invalid(
                "document title contains characters forbidden in XML 1.0".to_owned(),
            ));
        }
        if options.document_timestamp.is_none() {
            return Err(invalid(
                "requires explicit document_timestamp (UTC date, current, or source-date-epoch)"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

#[allow(dead_code)]
fn collect_optional_content_names_in_commands(commands: &[Command], names: &mut BTreeSet<String>) {
    for cmd in commands {
        match cmd {
            Command::BeginOptionalContent { name } => {
                names.insert(name.clone());
            }
            Command::DefineForm {
                commands: form_commands,
                ..
            }
            | Command::DefineIsolatedForm {
                commands: form_commands,
                ..
            } => collect_optional_content_names_in_commands(form_commands, names),
            _ => {}
        }
    }
}

#[allow(dead_code)]
fn collect_optional_content_names(document: &Document) -> Vec<String> {
    let mut names = BTreeSet::new();
    for page in &document.pages {
        collect_optional_content_names_in_commands(&page.commands, &mut names);
    }
    names.into_iter().collect()
}

#[allow(dead_code)]
fn collect_tag_records(document: &Document) -> Vec<TagRecord> {
    let mut records = Vec::new();
    for (page_index, page) in document.pages.iter().enumerate() {
        let mut stack: Vec<usize> = Vec::new();
        let mut artifact_depth = 0usize;
        let mut suppressed_depth = 0usize;
        let mut marked_content = Vec::new();
        for cmd in &page.commands {
            match cmd {
                Command::BeginTag {
                    role,
                    mcid,
                    alt,
                    scope,
                    column_span,
                    row_span,
                    group_only: _,
                    table_semantics,
                    ..
                } => {
                    if artifact_depth > 0 || suppressed_depth > 0 {
                        suppressed_depth += 1;
                        continue;
                    }
                    let parent = stack.last().copied();
                    let idx = records.len();
                    records.push(TagRecord {
                        page_index,
                        content_stream: TagContentStream::Page,
                        mcid: *mcid,
                        role: role.clone(),
                        alt: alt.clone(),
                        actual_text: None,
                        scope: scope.clone(),
                        parent,
                        column_span: *column_span,
                        row_span: *row_span,
                        table_semantics: table_semantics.clone(),
                        table_document: 0,
                        structure_id: None,
                        list_numbering: None,
                        html_figure_group: false,
                        link_source: None,
                        group_source: None,
                        destination_sources: Vec::new(),
                    });
                    stack.push(idx);
                }
                Command::BeginTagActualText {
                    role,
                    mcid,
                    actual_text,
                } => {
                    if artifact_depth > 0 || suppressed_depth > 0 {
                        suppressed_depth += 1;
                        continue;
                    }
                    let parent = stack.last().copied();
                    let idx = records.len();
                    records.push(TagRecord {
                        page_index,
                        content_stream: TagContentStream::Page,
                        mcid: Some(*mcid),
                        role: role.clone(),
                        alt: None,
                        actual_text: Some(actual_text.clone()),
                        scope: None,
                        parent,
                        column_span: None,
                        row_span: None,
                        table_semantics: None,
                        table_document: 0,
                        structure_id: None,
                        list_numbering: None,
                        html_figure_group: false,
                        link_source: None,
                        group_source: None,
                        destination_sources: Vec::new(),
                    });
                    stack.push(idx);
                }
                Command::EndTag => {
                    if suppressed_depth > 0 {
                        suppressed_depth -= 1;
                        continue;
                    }
                    let _ = stack.pop();
                }
                Command::BeginArtifact { .. } => {
                    marked_content.push(true);
                    artifact_depth += 1;
                }
                Command::BeginOptionalContent { .. } => marked_content.push(false),
                Command::EndMarkedContent if marked_content.pop() == Some(true) => {
                    artifact_depth = artifact_depth.saturating_sub(1);
                }
                _ => {}
            }
        }
    }
    records
}

#[allow(dead_code)]
fn collect_font_usage(
    document: &Document,
    registry: Option<&FontRegistry>,
    glyph_cache: &mut HashMap<String, BTreeMap<u16, String>>,
    options: &PdfOptions,
) -> HashMap<String, FontUsage> {
    let mut map: HashMap<String, FontUsage> = HashMap::new();
    let mut current_font = "Helvetica".to_string();

    for page in &document.pages {
        for cmd in &page.commands {
            match cmd {
                Command::SetFontName(name) => current_font = name.clone(),
                Command::DrawString { text, .. } | Command::DrawStringTransformed { text, .. } => {
                    let Some(registry) = registry else {
                        continue;
                    };
                    let Some(font) = registry.resolve(&current_font) else {
                        continue;
                    };
                    let usage = map.entry(current_font.clone()).or_default();
                    let cache_key = glyph_cache_key(&current_font, text);
                    let glyph_map = if let Some(cached) = glyph_cache.get(&cache_key) {
                        cached.clone()
                    } else {
                        let local_map = if options.shape_text && options.unicode_support {
                            if let Some(glyph_map) = shape_text_to_glyph_map(&font.data, text) {
                                glyph_map
                            } else {
                                let mut fallback = BTreeMap::new();
                                for ch in text.chars() {
                                    let gid = registry.map_glyph_id_for_char(&current_font, ch);
                                    if gid != 0 {
                                        fallback.entry(gid).or_insert(ch.to_string());
                                    }
                                }
                                fallback
                            }
                        } else {
                            let mut fallback = BTreeMap::new();
                            for ch in text.chars() {
                                let gid = registry.map_glyph_id_for_char(&current_font, ch);
                                if gid != 0 {
                                    fallback.entry(gid).or_insert(ch.to_string());
                                }
                            }
                            fallback
                        };
                        glyph_cache.insert(cache_key, local_map.clone());
                        local_map
                    };
                    for (gid, s) in glyph_map {
                        usage.glyph_map.entry(gid).or_insert(s);
                    }
                }
                _ => {}
            }
        }
    }
    map
}

#[allow(dead_code)]
fn collect_image_sources(document: &Document) -> Vec<String> {
    let mut sources = BTreeSet::new();
    for page in &document.pages {
        for cmd in &page.commands {
            if let Command::DrawImage { resource_id, .. } = cmd {
                sources.insert(resource_id.clone());
            }
        }
    }
    sources.into_iter().collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FontEncoding {
    WinAnsi,
    IdentityH,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct FontResource {
    resource: String,
    encoding: FontEncoding,
}

#[derive(Default)]
struct FontUsage {
    glyph_map: BTreeMap<u16, String>,
}

#[allow(dead_code)]
fn build_font_map(fonts: &[String]) -> BTreeMap<String, FontResource> {
    let mut map = BTreeMap::new();
    for (index, name) in fonts.iter().enumerate() {
        map.insert(
            name.clone(),
            FontResource {
                resource: format!("F{}", index + 1),
                encoding: FontEncoding::WinAnsi,
            },
        );
    }
    map
}

#[allow(dead_code)]
fn glyph_cache_key(font_name: &str, text: &str) -> String {
    let mut key = String::with_capacity(font_name.len() + 1 + text.len());
    key.push_str(font_name);
    key.push('\0');
    key.push_str(text);
    key
}

fn tj_cache_key(font_name: &str, font_size: Pt, text: &str) -> String {
    let mut key = String::with_capacity(font_name.len() + 1 + text.len() + 16);
    key.push_str(font_name);
    key.push('\0');
    key.push_str(&font_size.to_milli_i64().to_string());
    key.push('\0');
    key.push_str(text);
    key
}

#[allow(dead_code)]
fn cached_shape_text_to_tj(
    registry: &FontRegistry,
    font_name: &str,
    font_size: Pt,
    text: &str,
    tj_cache: &mut HashMap<String, String>,
    options: &PdfOptions,
) -> Option<String> {
    if !options.shape_text {
        return None;
    }
    let key = tj_cache_key(font_name, font_size, text);
    if let Some(cached) = tj_cache.get(&key) {
        return Some(cached.clone());
    }
    let tj = shape_text_to_tj(registry, font_name, font_size, text)?;
    tj_cache.insert(key, tj.clone());
    Some(tj)
}

#[allow(dead_code)]
fn build_extgstate_objects(
    document: &Document,
    start_id: usize,
) -> (
    Vec<String>,
    Vec<(String, usize)>,
    HashMap<(u16, u16), String>,
    usize,
) {
    // Map (fill_alpha, stroke_alpha) -> /GSn resource.
    let mut pairs: BTreeSet<(u16, u16)> = BTreeSet::new();
    for page in &document.pages {
        for cmd in &page.commands {
            if let Command::SetOpacity { fill, stroke } = cmd {
                let f = ((*fill * 1000.0).round() as i32).clamp(0, 1000) as u16;
                let s = ((*stroke * 1000.0).round() as i32).clamp(0, 1000) as u16;
                pairs.insert((f, s));
            }
        }
    }

    let mut objects = Vec::new();
    let mut resources = Vec::new();
    let mut name_map: HashMap<(u16, u16), String> = HashMap::new();
    let mut next_id = start_id;
    let mut index = 1usize;

    for (f, s) in pairs {
        let obj_id = next_id;
        next_id += 1;
        let name = format!("GS{}", index);
        index += 1;

        let ca = (f as f32) / 1000.0;
        let ca_stroke = (s as f32) / 1000.0;
        objects.push(format!(
            "<< /Type /ExtGState /ca {} /CA {} >>",
            fmt(ca),
            fmt(ca_stroke)
        ));
        resources.push((name.clone(), obj_id));
        name_map.insert((f, s), name);
    }

    (objects, resources, name_map, next_id)
}

#[allow(dead_code)]
fn build_shading_objects(
    document: &Document,
    start_id: usize,
    page_height: Pt,
    color_space: ColorSpace,
) -> (
    Vec<String>,
    Vec<(String, usize)>,
    HashMap<u64, String>,
    usize,
) {
    // Map shading hash -> /ShN resource.
    let mut unique: BTreeMap<u64, Shading> = BTreeMap::new();
    for page in &document.pages {
        for cmd in &page.commands {
            if let Command::ShadingFill(sh) = cmd {
                unique.entry(hash_shading(sh)).or_insert_with(|| sh.clone());
            }
        }
    }

    let mut objects = Vec::new();
    let mut resources = Vec::new();
    let mut name_map: HashMap<u64, String> = HashMap::new();
    let mut next_id = start_id;
    let mut index = 1usize;

    for (key, shading) in unique {
        let name = format!("Sh{}", index);
        index += 1;

        let (mut sh_objs, sh_obj_id, new_next) =
            shading_to_objects(&shading, next_id, page_height, color_space);
        next_id = new_next;

        objects.append(&mut sh_objs);
        resources.push((name.clone(), sh_obj_id));
        name_map.insert(key, name);
    }

    (objects, resources, name_map, next_id)
}

#[derive(Hash)]
enum ImageColorSpace {
    Gray,
    Rgb,
    Cmyk,
    Indexed(Vec<[u8; 3]>),
}

impl std::fmt::Display for ImageColorSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gray => f.write_str("/DeviceGray"),
            Self::Rgb => f.write_str("/DeviceRGB"),
            Self::Cmyk => f.write_str("/DeviceCMYK"),
            Self::Indexed(palette) => {
                write!(f, "[/Indexed /DeviceRGB {} <", palette.len() - 1)?;
                for [r, g, b] in palette {
                    write!(f, "{r:02X}{g:02X}{b:02X}")?;
                }
                f.write_str(">]")
            }
        }
    }
}

struct ImageData {
    width: u32,
    height: u32,
    color_space: ImageColorSpace,
    bits_per_component: u8,
    filter: &'static str,
    png_predictor: bool,
    decode: Option<&'static str>,
    data: Vec<u8>,
    alpha: Option<AlphaData>,
}

struct AlphaData {
    width: u32,
    height: u32,
    bits_per_component: u8,
    filter: &'static str,
    data: Vec<u8>,
}

struct ImageVariantData {
    image: ImageData,
    crop: Option<ResolvedImageSourceCrop>,
}

fn load_image(source: &str, options: &PdfOptions) -> Option<ImageData> {
    if let Some((mime, data)) = parse_data_uri(source) {
        return decode_image_bytes(data, Some(&mime), options);
    }

    let path = Path::new(source);
    let bytes = crate::assets::read_asset_path(path).ok()?;
    decode_image_bytes(bytes, None, options)
}

fn load_image_variant(
    source: &str,
    source_clip: ImageSourceClip,
    target_width: Pt,
    target_height: Pt,
) -> Option<ImageVariantData> {
    if let Some((mime, data)) = parse_data_uri(source) {
        return decode_image_bytes_variant(
            &data,
            Some(&mime),
            source_clip,
            target_width,
            target_height,
        );
    }

    let bytes = crate::assets::read_asset_path(Path::new(source)).ok()?;
    decode_image_bytes_variant(&bytes, None, source_clip, target_width, target_height)
}

fn image_data_from_premultiplied_rgba(
    width: u32,
    height: u32,
    premultiplied: &[u8],
) -> Option<ImageData> {
    let pixel_count = width.checked_mul(height)? as usize;
    if premultiplied.len() != pixel_count.checked_mul(4)? {
        return None;
    }

    let mut rgb = Vec::with_capacity(pixel_count * 3);
    let mut alpha = Vec::with_capacity(pixel_count);
    let mut has_alpha = false;
    for pixel in premultiplied.chunks_exact(4) {
        let a = pixel[3];
        has_alpha |= a != 255;
        let unpremultiply = |channel: u8| -> u8 {
            if a == 0 {
                0
            } else {
                ((channel as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
            }
        };
        rgb.extend_from_slice(&[
            unpremultiply(pixel[0]),
            unpremultiply(pixel[1]),
            unpremultiply(pixel[2]),
        ]);
        alpha.push(a);
    }

    Some(ImageData {
        width,
        height,
        color_space: ImageColorSpace::Rgb,
        bits_per_component: 8,
        filter: "/FlateDecode",
        png_predictor: false,
        decode: None,
        data: flate_compress(&rgb),
        alpha: has_alpha.then(|| AlphaData {
            width,
            height,
            bits_per_component: 8,
            filter: "/FlateDecode",
            data: flate_compress(&alpha),
        }),
    })
}

fn source_image_format(
    data: &[u8],
    mime: Option<&str>,
) -> Option<crate::image_native::ImageFormat> {
    if let Some(mime) = mime {
        if mime.contains("png") {
            Some(crate::image_native::ImageFormat::Png)
        } else if mime.contains("jpeg") || mime.contains("jpg") {
            Some(crate::image_native::ImageFormat::Jpeg)
        } else {
            None
        }
    } else {
        crate::image_native::guess_format(data).ok()
    }
}

fn jpeg_image(
    data: Vec<u8>,
    width: u32,
    height: u32,
    color: crate::image_native::ImageColor,
    adobe_transform: Option<u8>,
) -> ImageData {
    use crate::image_native::ImageColor;
    ImageData {
        width,
        height,
        color_space: match color {
            ImageColor::Gray | ImageColor::GrayAlpha => ImageColorSpace::Gray,
            ImageColor::Cmyk => ImageColorSpace::Cmyk,
            _ => ImageColorSpace::Rgb,
        },
        bits_per_component: 8,
        filter: "/DCTDecode",
        png_predictor: false,
        decode: (color == ImageColor::Cmyk && adobe_transform.is_some())
            .then_some("[1 0 1 0 1 0 1 0]"),
        data,
        alpha: None,
    }
}

fn decode_image_bytes(
    data: Vec<u8>,
    mime: Option<&str>,
    options: &PdfOptions,
) -> Option<ImageData> {
    use crate::image_native::{ImageFormat, PngOutput, PngStreamColor};
    let format = source_image_format(&data, mime);
    if format == Some(ImageFormat::Jpeg) {
        let info =
            crate::jpeg_native::embedding_info(&data, options.trusted_jpeg_passthrough).ok()?;
        return Some(jpeg_image(
            data,
            info.width,
            info.height,
            info.color.into(),
            info.adobe_transform,
        ));
    }
    if options.reuse_png_streams && format == Some(ImageFormat::Png) {
        return match crate::image_native::decode_png_with_options(&data, true).ok()? {
            PngOutput::Pixels(image) => image_from_pixels(image),
            PngOutput::Stream {
                width,
                height,
                bit_depth,
                color,
                compressed,
                alpha,
            } => Some(ImageData {
                width,
                height,
                color_space: match color {
                    PngStreamColor::Gray => ImageColorSpace::Gray,
                    PngStreamColor::Rgb => ImageColorSpace::Rgb,
                    PngStreamColor::Indexed(palette) => ImageColorSpace::Indexed(palette),
                },
                bits_per_component: bit_depth,
                filter: "/FlateDecode",
                png_predictor: true,
                decode: None,
                data: compressed,
                alpha: alpha.map(|a| image_alpha(width, height, &a)),
            }),
        };
    }
    image_from_pixels(crate::image_native::load_from_memory(&data).ok()?)
}

fn image_alpha(width: u32, height: u32, alpha: &[u8]) -> AlphaData {
    AlphaData {
        width,
        height,
        bits_per_component: 8,
        filter: "/FlateDecode",
        data: flate_compress(alpha),
    }
}

fn image_from_pixels(decoded: crate::image_native::DecodedImage) -> Option<ImageData> {
    let (width, height) = decoded.dimensions();
    let rgba = decoded.into_rgba8();
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    let mut alpha = Vec::with_capacity((width * height) as usize);
    let mut has_alpha = false;
    for pixel in rgba.pixels() {
        let [r, g, b, a] = pixel.0;
        if a != 255 {
            has_alpha = true;
        }
        rgb.extend_from_slice(&[r, g, b]);
        alpha.push(a);
    }

    let compressed = flate_compress(&rgb);
    let alpha = has_alpha.then(|| image_alpha(width, height, &alpha));
    Some(ImageData {
        width,
        height,
        color_space: ImageColorSpace::Rgb,
        bits_per_component: 8,
        filter: "/FlateDecode",
        png_predictor: false,
        decode: None,
        data: compressed,
        alpha,
    })
}

fn decode_image_bytes_variant(
    data: &[u8],
    mime: Option<&str>,
    source_clip: ImageSourceClip,
    target_width: Pt,
    target_height: Pt,
) -> Option<ImageVariantData> {
    let format = source_image_format(data, mime);
    let decoded = if let Some(format) = format {
        crate::image_native::load_from_memory_with_format(data, format).ok()?
    } else {
        crate::image_native::load_from_memory(data).ok()?
    };
    let (source_width, source_height) = decoded.dimensions();
    let crop = source_clip.resolve(target_width, target_height, source_width, source_height);
    let Some(crop) = crop else {
        // This path already decoded the source for cropping. Do not decode it again.
        let image = if format == Some(crate::image_native::ImageFormat::Jpeg) {
            jpeg_image(
                data.to_vec(),
                source_width,
                source_height,
                decoded.color(),
                decoded.jpeg_adobe_transform(),
            )
        } else {
            image_from_pixels(decoded)?
        };
        return Some(ImageVariantData { image, crop: None });
    };

    let rgba = decoded.into_rgba8();
    let source = rgba.as_raw();
    let pixel_count = crop.width.checked_mul(crop.height)? as usize;
    let mut rgb = Vec::with_capacity(pixel_count.checked_mul(3)?);
    let mut alpha = Vec::with_capacity(pixel_count);
    let mut has_alpha = false;
    for source_y in crop.y..crop.y + crop.height {
        let row_start = (u64::from(source_y)
            .checked_mul(u64::from(source_width))?
            .checked_add(u64::from(crop.x))?
            .checked_mul(4)?) as usize;
        let row_bytes = (crop.width as usize).checked_mul(4)?;
        let row = source.get(row_start..row_start.checked_add(row_bytes)?)?;
        for pixel in row.chunks_exact(4) {
            let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
            has_alpha |= a != 255;
            rgb.extend_from_slice(&[r, g, b]);
            alpha.push(a);
        }
    }
    let alpha = has_alpha.then(|| AlphaData {
        width: crop.width,
        height: crop.height,
        bits_per_component: 8,
        filter: "/FlateDecode",
        data: flate_compress(&alpha),
    });
    Some(ImageVariantData {
        image: ImageData {
            width: crop.width,
            height: crop.height,
            color_space: ImageColorSpace::Rgb,
            bits_per_component: 8,
            filter: "/FlateDecode",
            png_predictor: false,
            decode: None,
            data: flate_compress(&rgb),
            alpha,
        },
        crop: Some(crop),
    })
}

fn parse_data_uri(uri: &str) -> Option<(String, Vec<u8>)> {
    if !uri.starts_with("data:") {
        return None;
    }
    let parts: Vec<&str> = uri.splitn(2, ',').collect();
    if parts.len() != 2 {
        return None;
    }
    let header = parts[0];
    let data_part = parts[1];
    let mime = header
        .trim_start_matches("data:")
        .split(';')
        .next()
        .unwrap_or("application/octet-stream")
        .to_string();
    let data = if header.contains("base64") {
        crate::base64::decode_standard(data_part).ok()?
    } else {
        data_part.as_bytes().to_vec()
    };
    Some((mime, data))
}

fn flate_compress(data: &[u8]) -> Vec<u8> {
    crate::flate_native::zlib_deflate_parallel(data)
}

fn flate_compress_compiled_flow(data: &[u8], compression: CompiledFlowCompression) -> Vec<u8> {
    crate::flate_native::zlib_deflate_compiled_flow(data, compression)
}

fn hash_bytes(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

fn hash_image(image: &ImageData) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.width.hash(&mut hasher);
    image.height.hash(&mut hasher);
    image.color_space.hash(&mut hasher);
    image.bits_per_component.hash(&mut hasher);
    image.filter.hash(&mut hasher);
    image.png_predictor.hash(&mut hasher);
    image.decode.hash(&mut hasher);
    image.data.hash(&mut hasher);
    if let Some(alpha) = &image.alpha {
        alpha.data.hash(&mut hasher);
    }
    hasher.finish()
}

fn subset_font_name(font: &RegisteredFont, tag: Option<&[u8; 6]>) -> String {
    let base = sanitize_font_name(&font.name);
    let Some(tag) = tag else {
        return base;
    };
    let tag = std::str::from_utf8(tag).unwrap_or("AAAAAA");
    format!("{}+{}", tag, base)
}

fn truetype_font_object(font: &RegisteredFont, descriptor_id: usize, base_name: &str) -> String {
    let metrics = &font.metrics;
    let subtype = match font.program_kind {
        FontProgramKind::OpenTypeCff => "Type1",
        FontProgramKind::TrueType => "TrueType",
    };
    let widths = metrics
        .widths
        .iter()
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let encoding = if metrics.is_symbolic() {
        String::new()
    } else {
        " /Encoding /WinAnsiEncoding".to_string()
    };
    format!(
        "<< /Type /Font /Subtype /{} /BaseFont /{} /FirstChar {} /LastChar {} /Widths [{}] /FontDescriptor {} 0 R{} >>",
        subtype, base_name, metrics.first_char, metrics.last_char, widths, descriptor_id, encoding
    )
}

fn font_descriptor_object(font: &RegisteredFont, font_file_id: usize, base_name: &str) -> String {
    let metrics = &font.metrics;
    let mut flags = if metrics.is_symbolic() { 4 } else { 32 };
    if metrics.is_fixed_pitch {
        flags |= 1;
    }
    let font_file_entry = match font.program_kind {
        FontProgramKind::OpenTypeCff => "FontFile3",
        FontProgramKind::TrueType => "FontFile2",
    };
    format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /MissingWidth {} /{} {} 0 R >>",
        base_name,
        flags,
        metrics.bbox.0,
        metrics.bbox.1,
        metrics.bbox.2,
        metrics.bbox.3,
        metrics.italic_angle,
        metrics.ascent,
        metrics.descent,
        metrics.cap_height,
        metrics.stem_v,
        metrics.missing_width,
        font_file_entry,
        font_file_id
    )
}

fn output_intent_object(oi: &OutputIntent, icc_id: usize, profile: PdfProfile) -> String {
    let subtype = profile.output_intent_subtype();
    let mut dict = format!(
        "<< /Type /OutputIntent /S /{} /DestOutputProfile {} 0 R /OutputConditionIdentifier ({}) /OutputCondition ({})",
        subtype,
        icc_id,
        escape_pdf_string(&oi.identifier),
        escape_pdf_string(&oi.identifier),
    );
    dict.push_str(" /RegistryName (http://www.color.org)");
    let info = oi.info.as_deref().unwrap_or(&oi.identifier);
    dict.push_str(&format!(" /Info ({})", escape_pdf_string(info)));
    dict.push_str(" >>");
    dict
}

fn font_object(name: &str) -> String {
    let base = sanitize_font_name(crate::base14_metrics::canonical_name(name).unwrap_or(name));
    format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
        base
    )
}

fn font_resources(fonts: &[(String, usize)]) -> String {
    let mut entries = Vec::new();
    for (resource, font_id) in fonts {
        entries.push(format!("/{} {} 0 R", resource, font_id));
    }
    format!("<< {} >>", entries.join(" "))
}

fn xobject_resources(images: &[(String, usize)]) -> String {
    let mut entries = Vec::new();
    for (resource, image_id) in images {
        entries.push(format!("/{} {} 0 R", resource, image_id));
    }
    format!("<< {} >>", entries.join(" "))
}

fn extgstate_resources(states: &[(String, usize)]) -> String {
    let mut entries = Vec::new();
    for (resource, obj_id) in states {
        entries.push(format!("/{} {} 0 R", resource, obj_id));
    }
    format!("<< {} >>", entries.join(" "))
}

fn shading_resources(shadings: &[(String, usize)]) -> String {
    let mut entries = Vec::new();
    for (resource, obj_id) in shadings {
        entries.push(format!("/{} {} 0 R", resource, obj_id));
    }
    format!("<< {} >>", entries.join(" "))
}

fn optional_content_resources(entries: &[(String, usize)]) -> String {
    let mut out = Vec::new();
    for (resource, obj_id) in entries {
        out.push(format!("/{} {} 0 R", escape_pdf_name(resource), obj_id));
    }
    format!("<< {} >>", out.join(" "))
}

fn optional_content_group_object(name: &str) -> String {
    format!(
        "<< /Type /OCG /Name ({}) /Intent [/View /Design] /Usage << /View << /ViewState /ON >> /Print << /PrintState /ON >> >> >>",
        escape_pdf_string(name)
    )
}

fn ocproperties_dict(ocg_ids: &[usize]) -> String {
    if ocg_ids.is_empty() {
        return String::new();
    }
    let refs = ocg_ids
        .iter()
        .map(|id| format!("{} 0 R", id))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "<< /OCGs [{}] /D << /Order [{}] /ON [{}] /AS [<< /Event /View /Category [/View] /OCGs [{}] >> << /Event /Print /Category [/Print] /OCGs [{}] >>] >> >>",
        refs, refs, refs, refs, refs
    )
}

fn sanitize_font_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
        } else if ch == ' ' {
            out.push('-');
        }
    }
    if out.is_empty() {
        "Helvetica".to_string()
    } else {
        out
    }
}

// A fraction has no slash glyph. Keep the linear expression available to
// readers even in ordinary PDFs, without creating a structure tree or MCID.
// Nested paint tags in a formula must not close the outer replacement early.
#[derive(Default)]
struct UntaggedFormula {
    depth: usize,
}

impl UntaggedFormula {
    fn observe(&mut self, command: &Command, out: &mut String) {
        match command {
            Command::BeginTagActualText {
                role, actual_text, ..
            } if self.depth == 0 && role == "Formula" => {
                out.push_str(&format!(
                    "/Span <</ActualText {}>> BDC\n",
                    pdf_text_string(actual_text)
                ));
                self.depth = 1;
            }
            Command::BeginTag { .. } | Command::BeginTagActualText { .. } if self.depth > 0 => {
                self.depth += 1;
            }
            Command::EndTag if self.depth > 0 => {
                self.depth -= 1;
                if self.depth == 0 {
                    out.push_str("EMC\n");
                }
            }
            _ => {}
        }
    }
}

#[allow(dead_code)]
fn render_page(
    page: &Page,
    page_height: Pt,
    font_map: &BTreeMap<String, FontResource>,
    font_glyph_maps: &HashMap<String, BTreeMap<u16, String>>,
    image_map: &HashMap<String, String>,
    gs_map: &HashMap<(u16, u16), String>,
    gs_blend_map: &HashMap<MixBlendMode, String>,
    shading_map: &HashMap<u64, String>,
    registry: Option<&FontRegistry>,
    tj_cache: &mut HashMap<String, String>,
    options: &PdfOptions,
    page_index: usize,
    mut tag_records: Option<&mut Vec<TagRecord>>,
) -> String {
    let mut out = String::new();
    let mut current_font_size = Pt::from_f32(12.0);
    let mut current_font_name = "Helvetica".to_string();
    let mut current_fill = Color::BLACK;
    let mut graphics_state_stack: Vec<(Pt, String, Color)> = Vec::new();
    let mut tag_stack: Vec<usize> = Vec::new();
    let mut suppressed_tag_depth = 0usize;
    let mut explicit_artifact_depth = 0usize;
    let mut marked_content_stack = Vec::new();

    let mut untagged_formula = UntaggedFormula::default();
    for cmd in &page.commands {
        if !options.pdf_profile.emits_tagged_structure() {
            untagged_formula.observe(cmd, &mut out);
        }
        match cmd {
            Command::SaveState => {
                graphics_state_stack.push((
                    current_font_size,
                    current_font_name.clone(),
                    current_fill,
                ));
                out.push_str("q\n");
            }
            Command::RestoreState => {
                if let Some((font_size, font_name, fill)) = graphics_state_stack.pop() {
                    current_font_size = font_size;
                    current_font_name = font_name;
                    current_fill = fill;
                }
                out.push_str("Q\n");
            }
            Command::Translate(x, y) => {
                out.push_str(&format!("1 0 0 1 {} {} cm\n", fmt_pt(*x), fmt_pt(-*y)));
            }
            Command::CssTransformOrigin { x, y, inverse } => {
                let pdf_y = page_height - *y;
                let (tx, ty) = if *inverse { (-*x, -pdf_y) } else { (*x, pdf_y) };
                out.push_str(&format!("1 0 0 1 {} {} cm\n", fmt_pt(tx), fmt_pt(ty)));
            }
            Command::Scale(x, y) => {
                out.push_str(&format!("{} 0 0 {} 0 0 cm\n", fmt(*x), fmt(*y)));
            }
            Command::Rotate(angle) => {
                let (sin, cos) = crate::math::sin_cos(-*angle);
                out.push_str(&format!(
                    "{} {} {} {} 0 0 cm\n",
                    fmt(cos),
                    fmt(sin),
                    fmt(-sin),
                    fmt(cos)
                ));
            }
            Command::ConcatMatrix { a, b, c, d, e, f } => {
                out.push_str(&format!(
                    "{} {} {} {} {} {} cm\n",
                    fmt(*a),
                    fmt(-*b),
                    fmt(-*c),
                    fmt(*d),
                    fmt_pt(*e),
                    fmt_pt(-*f)
                ));
            }
            Command::Meta { .. } => {}
            Command::BeginTag {
                role,
                mcid,
                alt,
                scope,
                column_span,
                row_span,
                group_only,
                table_semantics,
                ..
            } => {
                if options.pdf_profile.emits_tagged_structure() {
                    if explicit_artifact_depth > 0 || suppressed_tag_depth > 0 {
                        suppressed_tag_depth += 1;
                        continue;
                    }
                    let role_raw = role.clone();
                    let role = escape_pdf_name(role);
                    if *group_only {
                        out.push_str(&format!("/{role} BMC\n"));
                    } else if let Some(mcid) = mcid {
                        out.push_str(&format!("/{role} <</MCID {}>> BDC\n", mcid));
                    }
                    if let Some(records) = tag_records.as_deref_mut() {
                        let parent = tag_stack.last().copied();
                        let idx = records.len();
                        records.push(TagRecord {
                            page_index,
                            content_stream: TagContentStream::Page,
                            mcid: *mcid,
                            role: role_raw,
                            alt: alt.clone(),
                            actual_text: None,
                            scope: scope.clone(),
                            parent,
                            column_span: *column_span,
                            row_span: *row_span,
                            table_semantics: table_semantics.clone(),
                            table_document: 0,
                            structure_id: None,
                            list_numbering: None,
                            html_figure_group: false,
                            link_source: None,
                            group_source: None,
                            destination_sources: Vec::new(),
                        });
                        tag_stack.push(idx);
                    }
                }
            }
            Command::BeginTagActualText {
                role,
                mcid,
                actual_text,
            } => {
                if options.pdf_profile.emits_tagged_structure() {
                    if explicit_artifact_depth > 0 || suppressed_tag_depth > 0 {
                        suppressed_tag_depth += 1;
                        continue;
                    }
                    let role_raw = role.clone();
                    let role = escape_pdf_name(role);
                    out.push_str(&format!(
                        "/{role} <</MCID {mcid} /ActualText {}>> BDC\n",
                        pdf_text_string(actual_text)
                    ));
                    if let Some(records) = tag_records.as_deref_mut() {
                        let parent = tag_stack.last().copied();
                        let idx = records.len();
                        records.push(TagRecord {
                            page_index,
                            content_stream: TagContentStream::Page,
                            mcid: Some(*mcid),
                            role: role_raw,
                            alt: None,
                            actual_text: Some(actual_text.clone()),
                            scope: None,
                            parent,
                            column_span: None,
                            row_span: None,
                            table_semantics: None,
                            table_document: 0,
                            structure_id: None,
                            list_numbering: None,
                            html_figure_group: false,
                            link_source: None,
                            group_source: None,
                            destination_sources: Vec::new(),
                        });
                        tag_stack.push(idx);
                    }
                }
            }
            Command::EndTag => {
                if options.pdf_profile.emits_tagged_structure() {
                    if suppressed_tag_depth > 0 {
                        suppressed_tag_depth -= 1;
                        continue;
                    }
                    out.push_str("EMC\n");
                    let _ = tag_stack.pop();
                }
            }
            Command::BeginArtifact { subtype } => {
                marked_content_stack.push(true);
                explicit_artifact_depth += 1;
                if let Some(subtype) = subtype.as_deref() {
                    out.push_str(&format!(
                        "/Artifact <</Subtype /{}>> BDC\n",
                        escape_pdf_name(subtype)
                    ));
                } else {
                    out.push_str("/Artifact BMC\n");
                }
            }
            Command::BeginOptionalContent { name } => {
                marked_content_stack.push(false);
                out.push_str(&format!("/OC /{} BDC\n", escape_pdf_name(name)));
            }
            Command::EndMarkedContent => {
                out.push_str("EMC\n");
                if marked_content_stack.pop() == Some(true) {
                    explicit_artifact_depth = explicit_artifact_depth.saturating_sub(1);
                }
            }
            Command::SetFillColor(color) => {
                current_fill = *color;
                out.push_str(&color_to_pdf_fill(*color, options.color_space));
            }
            Command::SetStrokeColor(color) => {
                out.push_str(&color_to_pdf_stroke(*color, options.color_space));
            }
            Command::SetLineWidth(width) => {
                out.push_str(&format!("{} w\n", fmt_pt(*width)));
            }
            Command::SetLineCap(cap) => {
                out.push_str(&format!("{} J\n", cap));
            }
            Command::SetLineJoin(join) => {
                out.push_str(&format!("{} j\n", join));
            }
            Command::SetMiterLimit(limit) => {
                out.push_str(&format!("{} M\n", fmt_pt(*limit)));
            }
            Command::SetDash { pattern, phase } => {
                let pat = if pattern.is_empty() {
                    "[]".to_string()
                } else {
                    let items = pattern
                        .iter()
                        .map(|v| fmt_pt(*v))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("[{}]", items)
                };
                out.push_str(&format!("{} {} d\n", pat, fmt_pt(*phase)));
            }
            Command::SetOpacity { fill, stroke } => {
                // Map opacity to an ExtGState resource. We quantize to 0..1000 in build_extgstate_objects.
                let k = ((*fill * 1000.0).round() as i32).clamp(0, 1000) as u16;
                let ks = ((*stroke * 1000.0).round() as i32).clamp(0, 1000) as u16;
                if let Some(name) = gs_map.get(&(k, ks)) {
                    out.push_str(&format!("/{} gs\n", name));
                }
            }
            Command::SetBlendMode { mode } => {
                if let Some(name) = gs_blend_map.get(mode) {
                    out.push_str(&format!("/{} gs\n", name));
                }
            }
            Command::ApplyBackdropFilter { .. } => {}
            Command::SetFontName(name) => {
                current_font_name = name.clone();
            }
            Command::SetFontSize(size) => {
                current_font_size = *size;
            }
            Command::SetTextRenderingMode(mode) => {
                out.push_str(&format!("{} Tr\n", (*mode).min(7)));
            }
            Command::ClipRect {
                x,
                y,
                width,
                height,
            } => {
                // Define a rectangular clipping path and apply it.
                // Coordinates are in our top-left-origin space; PDF uses bottom-left-origin.
                out.push_str(&format!(
                    "{} {} {} {} re\nW\nn\n",
                    fmt_pt(*x),
                    fmt_pt(page_height - *y - *height),
                    fmt_pt(*width),
                    fmt_pt(*height)
                ));
            }
            Command::ClipPath { evenodd } => {
                if *evenodd {
                    out.push_str("W*\n");
                } else {
                    out.push_str("W\n");
                }
                out.push_str("n\n");
            }
            Command::ShadingFill(shading) => {
                let key = hash_shading(shading);
                if let Some(name) = shading_map.get(&key) {
                    out.push_str(&format!("/{} sh\n", name));
                }
            }
            Command::MoveTo { x, y } => {
                out.push_str(&format!("{} {} m\n", fmt_pt(*x), fmt_pt(page_height - *y)));
            }
            Command::LineTo { x, y } => {
                out.push_str(&format!("{} {} l\n", fmt_pt(*x), fmt_pt(page_height - *y)));
            }
            Command::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {} {} c\n",
                    fmt_pt(*x1),
                    fmt_pt(page_height - *y1),
                    fmt_pt(*x2),
                    fmt_pt(page_height - *y2),
                    fmt_pt(*x),
                    fmt_pt(page_height - *y),
                ));
            }
            Command::ClosePath => out.push_str("h\n"),
            Command::Fill => out.push_str("f\n"),
            Command::FillEvenOdd => out.push_str("f*\n"),
            Command::Stroke => out.push_str("S\n"),
            Command::FillStroke => out.push_str("B\n"),
            Command::FillStrokeEvenOdd => out.push_str("B*\n"),
            Command::DrawString { x, y, text } => {
                out.push_str("BT\n");
                let font_res = font_map.get(&current_font_name);
                let resource = font_res.map(|v| v.resource.as_str()).unwrap_or("F1");
                out.push_str(&format!("/{} {} Tf\n", resource, fmt_pt(current_font_size)));
                out.push_str(&format!(
                    "{} {} Td\n",
                    fmt_pt(*x),
                    fmt_pt(page_height - *y - current_font_size)
                ));
                match font_res
                    .map(|v| v.encoding)
                    .unwrap_or(FontEncoding::WinAnsi)
                {
                    FontEncoding::WinAnsi => {
                        let encoded = encode_winansi_pdf_string(text);
                        out.push_str(&format!("({}) Tj\n", encoded.text));
                    }
                    FontEncoding::IdentityH => {
                        if let Some(registry) = registry {
                            if let Some(tj) = cached_shape_text_to_tj(
                                registry,
                                &current_font_name,
                                current_font_size,
                                text,
                                tj_cache,
                                options,
                            ) {
                                out.push_str(&tj);
                                out.push_str("ET\n");
                                continue;
                            }
                        }
                        let cmap = font_glyph_maps.get(&current_font_name);
                        let hex = encode_cid_hex(text, cmap);
                        out.push_str(&format!("{} Tj\n", hex));
                    }
                }
                out.push_str("ET\n");
            }
            Command::DrawStringTransformed {
                x,
                y,
                text,
                m00,
                m01,
                m10,
                m11,
            } => {
                out.push_str("BT\n");
                let font_res = font_map.get(&current_font_name);
                let resource = font_res
                    .map(|value| value.resource.as_str())
                    .unwrap_or("F1");
                out.push_str(&format!("/{} {} Tf\n", resource, fmt_pt(current_font_size)));
                out.push_str(&format!(
                    "{} {} {} {} {} {} Tm\n",
                    fmt(*m00),
                    fmt(*m01),
                    fmt(*m10),
                    fmt(*m11),
                    fmt_pt(*x),
                    fmt_pt(*y)
                ));
                match font_res
                    .map(|value| value.encoding)
                    .unwrap_or(FontEncoding::WinAnsi)
                {
                    FontEncoding::WinAnsi => {
                        let encoded = encode_winansi_pdf_string(text);
                        out.push_str(&format!("({}) Tj\n", encoded.text));
                    }
                    FontEncoding::IdentityH => {
                        if let Some(registry) = registry {
                            if let Some(tj) = cached_shape_text_to_tj(
                                registry,
                                &current_font_name,
                                current_font_size,
                                text,
                                tj_cache,
                                options,
                            ) {
                                out.push_str(&tj);
                                out.push_str("ET\n");
                                continue;
                            }
                        }
                        let cmap = font_glyph_maps.get(&current_font_name);
                        let hex = encode_cid_hex(text, cmap);
                        out.push_str(&format!("{} Tj\n", hex));
                    }
                }
                out.push_str("ET\n");
            }
            Command::DrawGlyphRun { .. } | Command::DrawSyntheticBoldGlyphRun { .. } => {
                // Raster-only command; PDF writer does not emit glyph runs directly.
            }
            Command::DrawRect {
                x,
                y,
                width,
                height,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} re\nf\n",
                    fmt_pt(*x),
                    fmt_pt(page_height - *y - *height),
                    fmt_pt(*width),
                    fmt_pt(*height)
                ));
            }
            Command::DrawImage {
                x,
                y,
                width,
                height,
                resource_id,
                ..
            } => {
                if let Some(name) = image_map.get(resource_id) {
                    let draw_y = page_height - *y - *height;
                    out.push_str("q\n");
                    out.push_str(&format!(
                        "{} 0 0 {} {} {} cm\n",
                        fmt_pt(*width),
                        fmt_pt(*height),
                        fmt_pt(*x),
                        fmt_pt(draw_y)
                    ));
                    out.push_str(&format!("/{} Do\n", name));
                    out.push_str("Q\n");
                } else {
                    out.push_str(&color_to_pdf_fill(current_fill, options.color_space));
                }
            }
            Command::DefineForm { .. } => {}
            Command::DefineIsolatedForm { .. } => {}
            Command::DrawForm { .. } => {}
            Command::DrawFilteredForm { .. } => {}
            Command::DrawMaskedForm { .. } => {}
        }
    }

    out
}

fn hash_shading(shading: &Shading) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    fn hash_f32(hasher: &mut std::collections::hash_map::DefaultHasher, v: f32) {
        v.to_bits().hash(hasher);
    }
    fn hash_color(hasher: &mut std::collections::hash_map::DefaultHasher, c: Color) {
        hash_f32(hasher, c.r);
        hash_f32(hasher, c.g);
        hash_f32(hasher, c.b);
    }
    fn hash_stops(hasher: &mut std::collections::hash_map::DefaultHasher, stops: &[ShadingStop]) {
        stops.len().hash(hasher);
        for s in stops {
            hash_f32(hasher, s.offset);
            hash_color(hasher, s.color);
            hash_f32(hasher, s.alpha);
        }
    }

    match shading {
        Shading::Axial {
            x0,
            y0,
            x1,
            y1,
            stops,
        } => {
            1u8.hash(&mut hasher);
            hash_f32(&mut hasher, *x0);
            hash_f32(&mut hasher, *y0);
            hash_f32(&mut hasher, *x1);
            hash_f32(&mut hasher, *y1);
            hash_stops(&mut hasher, stops);
        }
        Shading::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
            stops,
            hard_stops,
        } => {
            2u8.hash(&mut hasher);
            hard_stops.hash(&mut hasher);
            hash_f32(&mut hasher, *x0);
            hash_f32(&mut hasher, *y0);
            hash_f32(&mut hasher, *r0);
            hash_f32(&mut hasher, *x1);
            hash_f32(&mut hasher, *y1);
            hash_f32(&mut hasher, *r1);
            hash_stops(&mut hasher, stops);
        }
        Shading::Conic {
            center_x,
            center_y,
            radius,
            start_angle_deg,
            stops,
            hard_stops,
        } => {
            3u8.hash(&mut hasher);
            hard_stops.hash(&mut hasher);
            hash_f32(&mut hasher, *center_x);
            hash_f32(&mut hasher, *center_y);
            hash_f32(&mut hasher, *radius);
            hash_f32(&mut hasher, *start_angle_deg);
            hash_stops(&mut hasher, stops);
        }
    }
    hasher.finish()
}

fn hash_shading_at_height(shading: &Shading, page_height: Pt) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash_shading(shading).hash(&mut hasher);
    page_height.to_milli_i64().hash(&mut hasher);
    hasher.finish()
}

fn vector_alpha_mask_commands(commands: &[Command]) -> Option<Vec<Command>> {
    let mut output = Vec::with_capacity(commands.len());
    let mut saw_vector_shader = false;
    let hard_axial_shader_count = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::ShadingFill(shading @ Shading::Axial { .. })
                    if shading_has_alpha_discontinuity(shading)
            )
        })
        .count();
    for command in commands {
        match command {
            Command::ShadingFill(
                shading @ (Shading::Axial { .. } | Shading::Radial { .. } | Shading::Conic { .. }),
            ) => {
                // PDF axial stitching functions preserve coincident stops as
                // an exact vector half-plane. Radial and conic discontinuities
                // still use the cached raster path because their native PDF
                // approximations cannot represent every CSS hard-stop shape.
                if !matches!(shading, Shading::Axial { .. })
                    && shading_has_alpha_discontinuity(shading)
                {
                    return None;
                }
                if matches!(shading, Shading::Axial { .. })
                    && shading_has_alpha_discontinuity(shading)
                    && (hard_axial_shader_count != 1
                        || shading_alpha_discontinuity_count(shading) != 1)
                {
                    return None;
                }
                let stops = shading_stops(shading)
                    .iter()
                    .map(|stop| {
                        let coverage = stop.alpha.clamp(0.0, 1.0);
                        ShadingStop {
                            offset: stop.offset,
                            color: Color::rgb(coverage, coverage, coverage),
                            alpha: 1.0,
                        }
                    })
                    .collect();
                let mut compiled = with_shading_stops(shading, stops);
                if matches!(shading, Shading::Axial { .. })
                    && shading_has_alpha_discontinuity(shading)
                {
                    compiled = phase_hard_axial_mask_shading(compiled);
                }
                output.push(Command::ShadingFill(compiled));
                saw_vector_shader = true;
            }
            Command::SaveState
            | Command::RestoreState
            | Command::Translate(_, _)
            | Command::CssTransformOrigin { .. }
            | Command::Scale(_, _)
            | Command::Rotate(_)
            | Command::ConcatMatrix { .. }
            | Command::Meta { .. }
            | Command::SetFillColor(_)
            | Command::SetStrokeColor(_)
            | Command::SetLineWidth(_)
            | Command::SetLineCap(_)
            | Command::SetLineJoin(_)
            | Command::SetMiterLimit(_)
            | Command::SetDash { .. }
            | Command::ClipRect { .. }
            | Command::ClipPath { .. }
            | Command::MoveTo { .. }
            | Command::LineTo { .. }
            | Command::CurveTo { .. }
            | Command::ClosePath => output.push(command.clone()),
            Command::SetOpacity { fill, stroke }
                if *fill >= 1.0 - f32::EPSILON && *stroke >= 1.0 - f32::EPSILON => {}
            Command::SetBlendMode {
                mode: MixBlendMode::Normal,
            } => {}
            _ => return None,
        }
    }
    saw_vector_shader.then_some(output)
}

fn phase_hard_axial_mask_shading(shading: Shading) -> Shading {
    let Shading::Axial {
        x0,
        y0,
        x1,
        y1,
        stops,
    } = shading
    else {
        return shading;
    };
    let dx = x1 - x0;
    let dy = y1 - y0;
    let length = dx.hypot(dy);
    if length <= 1.0e-6 {
        return Shading::Axial {
            x0,
            y0,
            x1,
            y1,
            stops,
        };
    }

    // Chrome's device-space Type 1 mask shader retains the hard-stop pixel
    // on the opaque side. A PDF Type 2 stitching function samples the same
    // coincident stop one print-device pixel earlier, so advance the compiled
    // axis by one virtual print pixel while keeping the shader fully vector.
    let phase = 72.0 / PDF_FILTER_RASTER_DPI as f32;
    let phase_x = dx / length * phase;
    let phase_y = dy / length * phase;
    Shading::Axial {
        x0: x0 + phase_x,
        y0: y0 + phase_y,
        x1: x1 + phase_x,
        y1: y1 + phase_y,
        stops,
    }
}

fn shading_has_alpha_discontinuity(shading: &Shading) -> bool {
    shading_alpha_discontinuity_count(shading) != 0
}

fn shading_alpha_discontinuity_count(shading: &Shading) -> usize {
    shading_stops(shading)
        .windows(2)
        .filter(|pair| {
            (pair[1].offset - pair[0].offset).abs() <= 1.0e-6
                && (pair[1].alpha - pair[0].alpha).abs() > 1.0e-6
        })
        .count()
}

fn commands_have_alpha_discontinuity(commands: &[Command]) -> bool {
    commands.iter().any(|command| {
        matches!(command, Command::ShadingFill(shading) if shading_has_alpha_discontinuity(shading))
    })
}

fn shading_stops(shading: &Shading) -> &[ShadingStop] {
    match shading {
        Shading::Axial { stops, .. }
        | Shading::Radial { stops, .. }
        | Shading::Conic { stops, .. } => stops,
    }
}

fn with_shading_stops(shading: &Shading, stops: Vec<ShadingStop>) -> Shading {
    match shading {
        Shading::Axial { x0, y0, x1, y1, .. } => Shading::Axial {
            x0: *x0,
            y0: *y0,
            x1: *x1,
            y1: *y1,
            stops,
        },
        Shading::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
            hard_stops,
            ..
        } => Shading::Radial {
            x0: *x0,
            y0: *y0,
            r0: *r0,
            x1: *x1,
            y1: *y1,
            r1: *r1,
            stops,
            hard_stops: *hard_stops,
        },
        Shading::Conic {
            center_x,
            center_y,
            radius,
            start_angle_deg,
            hard_stops,
            ..
        } => Shading::Conic {
            center_x: *center_x,
            center_y: *center_y,
            radius: *radius,
            start_angle_deg: *start_angle_deg,
            stops,
            hard_stops: *hard_stops,
        },
    }
}

fn sample_shading_stop(stops: &[ShadingStop], position: f32) -> ShadingStop {
    let position = position.clamp(0.0, 1.0);
    let Some(first) = stops.first().copied() else {
        return ShadingStop {
            offset: position,
            color: Color::BLACK,
            alpha: 0.0,
        };
    };
    if position <= first.offset {
        return ShadingStop {
            offset: position,
            ..first
        };
    }
    for pair in stops.windows(2) {
        if position > pair[1].offset {
            continue;
        }
        let span = pair[1].offset - pair[0].offset;
        let amount = if span <= 1.0e-6 {
            1.0
        } else {
            ((position - pair[0].offset) / span).clamp(0.0, 1.0)
        };
        return ShadingStop {
            offset: position,
            color: Color::rgb(
                pair[0].color.r + (pair[1].color.r - pair[0].color.r) * amount,
                pair[0].color.g + (pair[1].color.g - pair[0].color.g) * amount,
                pair[0].color.b + (pair[1].color.b - pair[0].color.b) * amount,
            ),
            alpha: pair[0].alpha + (pair[1].alpha - pair[0].alpha) * amount,
        };
    }
    ShadingStop {
        offset: position,
        ..stops[stops.len() - 1]
    }
}

fn alpha_only_shading(shading: &Shading) -> Shading {
    let stops = shading_stops(shading)
        .iter()
        .map(|stop| {
            let alpha = stop.alpha.clamp(0.0, 1.0);
            ShadingStop {
                offset: stop.offset,
                color: Color::rgb(alpha, alpha, alpha),
                alpha: 1.0,
            }
        })
        .collect();
    with_shading_stops(shading, stops)
}

fn premultiplied_color_shading(shading: &Shading) -> Shading {
    // CSS interpolates translucent stops in premultiplied colour space. A PDF
    // shading interpolates colour and the soft-mask alpha independently, so
    // sample the unpremultiplied colour curve finely enough to keep 8-bit
    // raster output within one channel value of the authored gradient.
    const SAMPLES_PER_SEGMENT: usize = 128;

    fn sample(a: ShadingStop, b: ShadingStop, t: f32) -> ShadingStop {
        let alpha_a = a.alpha.clamp(0.0, 1.0);
        let alpha_b = b.alpha.clamp(0.0, 1.0);
        let alpha = alpha_a + (alpha_b - alpha_a) * t;
        let channel = |ca: f32, cb: f32| {
            if alpha <= f32::EPSILON {
                0.0
            } else {
                (ca * alpha_a + (cb * alpha_b - ca * alpha_a) * t) / alpha
            }
        };
        ShadingStop {
            offset: a.offset + (b.offset - a.offset) * t,
            color: Color::rgb(
                channel(a.color.r, b.color.r),
                channel(a.color.g, b.color.g),
                channel(a.color.b, b.color.b),
            ),
            alpha: 1.0,
        }
    }

    let source = shading_stops(shading);
    if source.len() < 2 {
        return with_shading_stops(
            shading,
            source
                .iter()
                .map(|stop| ShadingStop {
                    alpha: 1.0,
                    ..*stop
                })
                .collect(),
        );
    }

    let mut stops = Vec::with_capacity((source.len() - 1) * SAMPLES_PER_SEGMENT + 1);
    stops.push(sample(source[0], source[1], 0.0));
    for pair in source.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if (b.offset - a.offset).abs() <= f32::EPSILON {
            stops.push(sample(a, b, 1.0));
            continue;
        }
        for step in 1..=SAMPLES_PER_SEGMENT {
            stops.push(sample(a, b, step as f32 / SAMPLES_PER_SEGMENT as f32));
        }
    }
    with_shading_stops(shading, stops)
}

fn shading_to_objects(
    shading: &Shading,
    start_id: usize,
    page_height: Pt,
    color_space: ColorSpace,
) -> (Vec<String>, usize, usize) {
    // Returns (objects, shading_obj_id, next_id).
    // We emit the /Function objects first, then the shading dict.
    let mut objects: Vec<String> = Vec::new();
    let mut next_id = start_id;

    let stops = match shading {
        Shading::Axial { stops, .. } => stops.clone(),
        Shading::Radial { stops, .. } => stops.clone(),
        Shading::Conic { stops, .. } => stops.clone(),
    };

    let hard_stops = matches!(
        shading,
        Shading::Radial {
            hard_stops: true,
            ..
        }
    );
    // Give a discontinuous final color a nonempty interval in a radial PDF
    // shading. Readers can otherwise extend the incoming side of a zero-width
    // final interval, despite the function having the correct value at t=1.
    // Extending geometry and Domain together preserves every original stop.
    let radial_extension = match shading {
        Shading::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
            hard_stops: false,
            ..
        } => {
            let end = [
                x0 + 2.0 * (x1 - x0),
                y0 + 2.0 * (y1 - y0),
                r0 + 2.0 * (r1 - r0),
            ];
            (*r0 >= 0.0
                && *r1 >= 0.0
                && end[2] >= 0.0
                && end.iter().all(|value| value.is_finite())
                && end != [*x1, *y1, *r1])
            .then_some(end)
        }
        _ => None,
    };
    let (fun_objects, fun_id, new_next, extended) = if hard_stops {
        let (objects, function, next) =
            build_hard_gradient_function_object(&stops, next_id, color_space);
        (objects, function, next, false)
    } else {
        build_gradient_function_objects_with_terminal_extension(
            &stops,
            next_id,
            color_space,
            radial_extension.is_some(),
        )
    };
    objects.extend(fun_objects);
    next_id = new_next;

    let sh_obj_id = next_id;
    next_id += 1;

    let space = match color_space {
        ColorSpace::Rgb => "/DeviceRGB",
        ColorSpace::Cmyk => "/DeviceCMYK",
    };
    let sh_dict = match shading {
        Shading::Axial { x0, y0, x1, y1, .. } => format!(
            "<< /ShadingType 2 /ColorSpace {} /Coords [{} {} {} {}] /Function {} 0 R /Extend [true true] >>",
            space,
            fmt(*x0),
            fmt(page_height.to_f32() - *y0),
            fmt(*x1),
            fmt(page_height.to_f32() - *y1),
            fun_id,
        ),
        Shading::Radial {
            x0,
            y0,
            r1,
            hard_stops: true,
            ..
        } => format!(
            "<< /ShadingType 1 /ColorSpace {} /Domain [-1000 1000 -1000 1000] /Matrix [{} 0 0 -{} {} {}] /Function {} 0 R >>",
            space,
            fmt(*r1),
            fmt(*r1),
            fmt(*x0),
            fmt(page_height.to_f32() - *y0),
            fun_id,
        ),
        Shading::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
            ..
        } => {
            let end = if extended {
                radial_extension.expect("extended radial function has matching geometry")
            } else {
                [*x1, *y1, *r1]
            };
            format!(
                "<< /ShadingType 3 /ColorSpace {} /Coords [{} {} {} {} {} {}]{} /Function {} 0 R /Extend [true true] >>",
                space,
                fmt(*x0),
                fmt(page_height.to_f32() - *y0),
                fmt(*r0),
                fmt(end[0]),
                fmt(page_height.to_f32() - end[1]),
                fmt(end[2]),
                if extended { " /Domain [0 2]" } else { "" },
                fun_id,
            )
        }
        // Conic shaders are lowered directly into the content stream by the
        // streaming writer. This fallback keeps the legacy object collector
        // total without making it part of the active conic path.
        Shading::Conic {
            center_x,
            center_y,
            radius,
            ..
        } => format!(
            "<< /ShadingType 2 /ColorSpace {} /Coords [{} {} {} {}] /Function {} 0 R /Extend [true true] >>",
            space,
            fmt(*center_x),
            fmt(page_height.to_f32() - *center_y),
            fmt(*center_x),
            fmt(page_height.to_f32() - *center_y + *radius),
            fun_id,
        ),
    };
    objects.push(sh_dict);

    (objects, sh_obj_id, next_id)
}

fn build_hard_gradient_function_object(
    stops: &[ShadingStop],
    start_id: usize,
    color_space: ColorSpace,
) -> (Vec<String>, usize, usize) {
    let mut stops = stops.to_vec();
    stops.sort_by(|a, b| {
        a.offset
            .partial_cmp(&b.offset)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut bands = Vec::new();
    for pair in stops.windows(2) {
        if pair[1].offset - pair[0].offset <= 1.0e-6 {
            continue;
        }
        bands.push((pair[1].offset.clamp(0.0, 1.0), pair[0].color));
    }
    if bands.is_empty() {
        return build_gradient_function_objects(stops.as_slice(), start_id, color_space);
    }

    let components = |color: Color| {
        color_components(color, color_space)
            .iter()
            .map(|value| fmt(*value))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut body = format!("pop {}", components(bands[bands.len() - 1].1));
    for (end, color) in bands.iter().copied().take(bands.len() - 1).rev() {
        body = format!(
            "dup {} le {{ pop {} }} {{ {} }} ifelse",
            fmt(end),
            components(color),
            body
        );
    }
    let program = format!("{{ dup mul exch dup mul add sqrt {} }}", body);
    let component_count = color_components(Color::BLACK, color_space).len();
    let range = (0..component_count)
        .map(|_| "0 1")
        .collect::<Vec<_>>()
        .join(" ");
    let object = format!(
        "<< /FunctionType 4 /Domain [-1000 1000 -1000 1000] /Range [{}] /Length {} >>\nstream\n{}\nendstream",
        range,
        program.as_bytes().len(),
        program
    );
    (vec![object], start_id, start_id + 1)
}

fn build_gradient_function_objects(
    stops: &[ShadingStop],
    start_id: usize,
    color_space: ColorSpace,
) -> (Vec<String>, usize, usize) {
    let (objects, function, next, _) = build_gradient_function_objects_with_terminal_extension(
        stops,
        start_id,
        color_space,
        false,
    );
    (objects, function, next)
}

fn build_gradient_function_objects_with_terminal_extension(
    stops: &[ShadingStop],
    start_id: usize,
    color_space: ColorSpace,
    extend_terminal: bool,
) -> (Vec<String>, usize, usize, bool) {
    // Map normalized stops to output components. A radial terminal color may
    // continue through t=2 when the shading geometry is extended with it.
    // For 0/1 stops: emit a constant-ish Type 2 function.
    // Stitch nonempty stop intervals with a Type 3 function. Coincident stops
    // supply the colors on either side of a discontinuity, not another interval.
    let mut stops = stops.to_vec();
    if stops.is_empty() {
        stops.push(ShadingStop {
            offset: 0.0,
            color: Color::BLACK,
            alpha: 1.0,
        });
        stops.push(ShadingStop {
            offset: 1.0,
            color: Color::BLACK,
            alpha: 1.0,
        });
    } else if stops.len() == 1 {
        stops.push(ShadingStop {
            offset: 1.0,
            color: stops[0].color,
            alpha: stops[0].alpha,
        });
    }

    // Normalize + sort.
    for s in &mut stops {
        s.offset = s.offset.clamp(0.0, 1.0);
    }
    stops.sort_by(|a, b| {
        a.offset
            .partial_cmp(&b.offset)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Ensure first/last are 0/1.
    if stops[0].offset > 0.0 {
        stops.insert(
            0,
            ShadingStop {
                offset: 0.0,
                color: stops[0].color,
                alpha: stops[0].alpha,
            },
        );
    }
    if stops[stops.len() - 1].offset < 1.0 {
        let last = stops[stops.len() - 1];
        stops.push(ShadingStop {
            offset: 1.0,
            color: last.color,
            alpha: last.alpha,
        });
    }

    // PDF 32000-1, 7.10.4 requires increasing interior Bounds. Compare the
    // serialized offsets: distinct f32 stops can round to the same PDF real.
    let positions: Vec<String> = stops.iter().map(|stop| fmt(stop.offset)).collect();
    let mut segments: Vec<(ShadingStop, ShadingStop)> = stops
        .windows(2)
        .zip(positions.windows(2))
        .filter(|(_, positions)| positions[0] != positions[1])
        .map(|(pair, _)| (pair[0], pair[1]))
        .collect();
    let last = *stops.last().expect("gradient has normalized endpoints");
    let terminal_discontinuity = segments.last().map(|(_, end)| end.color) != Some(last.color);
    if terminal_discontinuity {
        // The specification permits a final bound equal to Domain[1]. Preserve
        // the last color at t=1; radial emission can give this constant segment
        // a nonempty domain without changing the interpolation approaching it.
        segments.push((last, last));
    }
    let extended = extend_terminal && terminal_discontinuity;

    let mut objects: Vec<String> = Vec::new();
    let mut next_id = start_id;

    let mut seg_fun_ids: Vec<usize> = Vec::new();
    for (start, end) in &segments {
        let f_id = next_id;
        next_id += 1;
        seg_fun_ids.push(f_id);
        let c0 = start.color;
        let c1 = end.color;
        let c0_vals = color_components(c0, color_space);
        let c1_vals = color_components(c1, color_space);
        let c0_str = c0_vals
            .iter()
            .map(|v| fmt(*v))
            .collect::<Vec<_>>()
            .join(" ");
        let c1_str = c1_vals
            .iter()
            .map(|v| fmt(*v))
            .collect::<Vec<_>>()
            .join(" ");
        objects.push(format!(
            "<< /FunctionType 2 /Domain [0 1] /C0 [{}] /C1 [{}] /N 1 >>",
            c0_str, c1_str,
        ));
    }

    if seg_fun_ids.len() == 1 {
        return (objects, seg_fun_ids[0], next_id, false);
    }

    let stitch_id = next_id;
    next_id += 1;
    let mut bounds: Vec<String> = Vec::new();
    for (_, end) in segments.iter().take(segments.len() - 1) {
        bounds.push(fmt(end.offset));
    }
    let mut encode: Vec<String> = Vec::new();
    for _ in 0..seg_fun_ids.len() {
        encode.push("0".to_string());
        encode.push("1".to_string());
    }
    let fun_refs = seg_fun_ids
        .iter()
        .map(|id| format!("{} 0 R", id))
        .collect::<Vec<_>>()
        .join(" ");

    objects.push(format!(
        "<< /FunctionType 3 /Domain [0 {}] /Functions [{}] /Bounds [{}] /Encode [{}] >>",
        if extended { 2 } else { 1 },
        fun_refs,
        bounds.join(" "),
        encode.join(" "),
    ));

    (objects, stitch_id, next_id, extended)
}

fn metadata_stream_object(content: &str) -> String {
    let length = content.as_bytes().len();
    format!(
        "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{}\nendstream",
        length, content
    )
}

fn pdfa4f_seed_embedded_file_stream_object() -> String {
    const CONTENT: &str = "FullBleed deterministic PDF/A-4f associated file seed.";
    format!(
        "<< /Type /EmbeddedFile /Subtype /text#2Fplain /Params << /Size {} /CreationDate (D:19700101000000Z) /ModDate (D:19700101000000Z) >> /Length {} >>\nstream\n{}\nendstream",
        CONTENT.as_bytes().len(),
        CONTENT.as_bytes().len(),
        CONTENT
    )
}

fn pdfa4f_seed_file_spec_object(embedded_file_id: usize) -> String {
    "<< /Type /Filespec /F (fullbleed-pdfa4f-seed.txt) /UF (fullbleed-pdfa4f-seed.txt) /Desc (FullBleed PDF/A-4f associated file seed) /AFRelationship /Data /EF << /F {id} 0 R /UF {id} 0 R >> >>"
        .replace("{id}", &embedded_file_id.to_string())
}

fn pdfa4f_seed_names_object(file_spec_id: usize) -> String {
    format!(
        "<< /Names [(fullbleed-pdfa4f-seed.txt) {} 0 R] >>",
        file_spec_id
    )
}

fn deterministic_file_id(
    profile: PdfProfile,
    version: PdfVersion,
    lang: Option<&str>,
    title: Option<&str>,
    page_count: usize,
    object_count: usize,
    xref_start: usize,
) -> String {
    let version = match version {
        PdfVersion::Pdf16 => "1.6",
        PdfVersion::Pdf17 => "1.7",
        PdfVersion::Pdf20 => "2.0",
    };
    let mut state = 0xcbf29ce484222325u64;
    fn mix(state: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *state ^= u64::from(*byte);
            *state = state.wrapping_mul(0x100000001b3);
        }
        *state ^= 0xff;
        *state = state.wrapping_mul(0x100000001b3);
    }
    mix(&mut state, b"fullbleed-pdf-id-v1");
    mix(&mut state, profile.as_str().as_bytes());
    mix(&mut state, version.as_bytes());
    if let Some(lang) = lang {
        mix(&mut state, lang.as_bytes());
    }
    if let Some(title) = title {
        mix(&mut state, title.as_bytes());
    }
    mix(&mut state, page_count.to_string().as_bytes());
    mix(&mut state, object_count.to_string().as_bytes());
    mix(&mut state, xref_start.to_string().as_bytes());
    let first = state;
    mix(&mut state, b"secondary");
    let second = state;
    format!("{:016X}{:016X}", first, second)
}

fn page_box_entries(profile: PdfProfile, geometry: PageGeometry) -> String {
    let extent = geometry.presentation.media_extent();
    let has_sheet_area = extent > Pt::ZERO;
    if !profile.uses_pdfx_page_boxes() && !has_sheet_area {
        return String::new();
    }
    let trim_left = if has_sheet_area { extent } else { Pt::ZERO };
    let trim_bottom = trim_left;
    let trim_right = geometry.media_size.width - trim_left;
    let trim_top = geometry.media_size.height - trim_bottom;
    format!(
        " /TrimBox [{} {} {} {}] /BleedBox [0 0 {} {}] /CropBox [0 0 {} {}]",
        fmt_pt(trim_left),
        fmt_pt(trim_bottom),
        fmt_pt(trim_right),
        fmt_pt(trim_top),
        fmt_pt(geometry.media_size.width),
        fmt_pt(geometry.media_size.height),
        fmt_pt(geometry.media_size.width),
        fmt_pt(geometry.media_size.height),
    )
}

fn info_object(title: Option<&str>, profile: PdfProfile, identity: Option<&PdfIdentity>) -> String {
    let mut entries: Vec<String> = Vec::new();
    if let Some(title) = title {
        entries.push(format!("/Title {}", pdf_text_string(title)));
    }
    if matches!(profile, PdfProfile::PdfX4 | PdfProfile::PdfVt1) {
        entries.push("/GTS_PDFXVersion (PDF/X-4)".to_string());
        entries.push("/Trapped /False".to_string());
    }
    if profile == PdfProfile::PdfVt1 {
        entries.push("/GTS_PDFVTVersion (PDF/VT-1)".to_string());
    }
    if let Some(identity) = identity {
        let date = identity.timestamp.pdf_date();
        entries.push(format!(
            "/CreationDate ({date}) /ModDate ({date}) /Producer (FullBleed)"
        ));
    }
    if entries.is_empty() {
        entries.push("/Producer (FullBleed)".to_string());
    }
    format!("<< {} >>", entries.join(" "))
}

#[allow(dead_code)]
fn build_pdf(
    objects: Vec<String>,
    catalog_id: usize,
    info_id: Option<usize>,
    version: PdfVersion,
) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(pdf_header_bytes(version));
    out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::new();
    for (index, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        let obj_id = index + 1;
        out.extend_from_slice(format!("{} 0 obj\n", obj_id).as_bytes());
        out.extend_from_slice(obj.as_bytes());
        out.extend_from_slice(b"\nendobj\n");
    }

    let xref_start = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
    }

    let mut trailer = format!(
        "trailer\n<< /Size {} /Root {} 0 R",
        objects.len() + 1,
        catalog_id
    );
    if let Some(info_id) = info_id {
        trailer.push_str(&format!(" /Info {} 0 R", info_id));
    }
    trailer.push_str(&format!(" >>\nstartxref\n{}\n%%EOF", xref_start));
    out.extend_from_slice(trailer.as_bytes());

    out
}

fn write_pdf_object<W: Write>(
    writer: &mut W,
    offset: &mut usize,
    offsets: &mut [usize],
    obj_id: usize,
    body: &str,
) -> io::Result<()> {
    if let Some(slot) = offsets.get_mut(obj_id) {
        *slot = *offset;
    }
    write_str(writer, &format!("{} 0 obj\n", obj_id), offset)?;
    write_bytes(writer, body.as_bytes(), offset)?;
    write_bytes(writer, b"\nendobj\n", offset)?;
    Ok(())
}

fn write_pdf_stream_object<W: Write>(
    writer: &mut W,
    offset: &mut usize,
    offsets: &mut [usize],
    obj_id: usize,
    dict_entries: &str,
    stream_data: &[u8],
) -> io::Result<()> {
    if let Some(slot) = offsets.get_mut(obj_id) {
        *slot = *offset;
    }
    write_str(writer, &format!("{} 0 obj\n", obj_id), offset)?;
    if dict_entries.trim().is_empty() {
        write_str(
            writer,
            &format!("<< /Length {} >>\nstream\n", stream_data.len()),
            offset,
        )?;
    } else {
        write_str(
            writer,
            &format!(
                "<< {} /Length {} >>\nstream\n",
                dict_entries.trim(),
                stream_data.len()
            ),
            offset,
        )?;
    }
    write_bytes(writer, stream_data, offset)?;
    write_bytes(writer, b"\nendstream\nendobj\n", offset)?;
    Ok(())
}

fn write_bytes<W: Write>(writer: &mut W, data: &[u8], offset: &mut usize) -> io::Result<()> {
    writer.write_all(data)?;
    *offset += data.len();
    Ok(())
}

fn write_str<W: Write>(writer: &mut W, data: &str, offset: &mut usize) -> io::Result<()> {
    write_bytes(writer, data.as_bytes(), offset)
}

fn escape_pdf_string(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn pdf_text_string(input: &str) -> String {
    if input.is_ascii() {
        return format!("({})", escape_pdf_string(input));
    }
    let mut out = String::from("<FEFF");
    for code_unit in input.encode_utf16() {
        out.push_str(&format!("{code_unit:04X}"));
    }
    out.push('>');
    out
}

struct WinAnsiEncoded {
    text: String,
    replaced: usize,
    fallbacks: usize,
}

fn encode_winansi_pdf_string(input: &str) -> WinAnsiEncoded {
    let mut out = String::new();
    let mut replaced = 0usize;
    let mut fallbacks = 0usize;
    for ch in input.chars() {
        let encoded = crate::pdf_encodings::encode_win_ansi_char(ch);
        replaced += usize::from(matches!(
            encoded,
            crate::pdf_encodings::WinAnsiChar::Replacement
        ));
        fallbacks += usize::from(matches!(
            encoded,
            crate::pdf_encodings::WinAnsiChar::AsciiFallback(_)
        ));
        for &byte in encoded.bytes() {
            match byte {
                b'\\' => out.push_str("\\\\"),
                b'(' => out.push_str("\\("),
                b')' => out.push_str("\\)"),
                b'\n' => out.push_str("\\n"),
                b'\r' => out.push_str("\\r"),
                b if b < 0x20 || b >= 0x7f => out.push_str(&format!("\\{:03o}", b)),
                b => out.push(b as char),
            }
        }
    }

    WinAnsiEncoded {
        text: out,
        replaced,
        fallbacks,
    }
}

fn truncate_preview(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    let mut out = String::new();
    for (idx, ch) in input.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        out.push(ch);
    }
    out.push_str("...");
    out
}

pub(crate) fn escape_pdf_name(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
        } else {
            // PDF name escaping: # followed by two hex digits.
            let mut buf = [0u8; 4];
            for b in ch.encode_utf8(&mut buf).as_bytes() {
                out.push('#');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    if out.is_empty() {
        "Span".to_string()
    } else {
        out
    }
}

fn escape_xml_text(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_xmp_metadata(
    profile: PdfProfile,
    version: PdfVersion,
    lang: Option<&str>,
    title: Option<&str>,
    timestamp: &PdfTimestamp,
    identity: Option<&PdfIdentity>,
) -> Option<String> {
    if matches!(profile, PdfProfile::None) {
        return None;
    }

    let mut out = String::new();
    out.push_str(r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>"#);
    out.push_str("\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    out.push_str("<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    out.push_str("<rdf:Description xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" ");
    out.push_str(&format!(
        "xmp:CreateDate=\"{0}\" xmp:ModifyDate=\"{0}\" xmp:MetadataDate=\"{0}\"/>\n",
        timestamp.as_str()
    ));
    if let Some(identity) = identity {
        out.push_str(&format!("<rdf:Description xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\" xmpMM:DocumentID=\"{}\" xmpMM:InstanceID=\"{}\" xmpMM:VersionID=\"1\" xmpMM:RenditionClass=\"default\"/>\n", identity.document_id, identity.instance_id));
    }
    out.push_str("<rdf:Description xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" ");
    out.push_str("pdf:Producer=\"FullBleed\" ");
    if profile.uses_pdfx_page_boxes() {
        out.push_str("pdf:Trapped=\"False\" ");
    }
    out.push_str(&format!(
        "pdf:PDFVersion=\"{}\"/>\n",
        match version {
            PdfVersion::Pdf16 => "1.6",
            PdfVersion::Pdf17 => "1.7",
            PdfVersion::Pdf20 => "2.0",
        }
    ));

    match profile {
        PdfProfile::PdfA1a => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"1\" pdfaid:conformance=\"A\"/>\n");
        }
        PdfProfile::PdfA1b => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"1\" pdfaid:conformance=\"B\"/>\n");
        }
        PdfProfile::PdfA2a => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"2\" pdfaid:conformance=\"A\"/>\n");
        }
        PdfProfile::PdfA2b => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"2\" pdfaid:conformance=\"B\"/>\n");
        }
        PdfProfile::PdfA2u => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"2\" pdfaid:conformance=\"U\"/>\n");
        }
        PdfProfile::PdfA3a => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"3\" pdfaid:conformance=\"A\"/>\n");
        }
        PdfProfile::PdfA3b => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"3\" pdfaid:conformance=\"B\"/>\n");
        }
        PdfProfile::PdfA3u => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"3\" pdfaid:conformance=\"U\"/>\n");
        }
        PdfProfile::PdfA4 => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"4\" pdfaid:rev=\"2020\"/>\n");
        }
        PdfProfile::PdfA4e => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"4\" pdfaid:conformance=\"E\" pdfaid:rev=\"2020\"/>\n");
        }
        PdfProfile::PdfA4f => {
            out.push_str("<rdf:Description xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" ");
            out.push_str("pdfaid:part=\"4\" pdfaid:conformance=\"F\" pdfaid:rev=\"2020\"/>\n");
        }
        PdfProfile::PdfX4 => {
            out.push_str("<rdf:Description xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\">");
            out.push_str("<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>");
            out.push_str("</rdf:Description>\n");
        }
        PdfProfile::PdfUa1 => {
            out.push_str("<rdf:Description xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\" ");
            out.push_str("pdfuaid:part=\"1\"/>\n");
        }
        PdfProfile::PdfUa2 => {
            out.push_str("<rdf:Description xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\" ");
            out.push_str("pdfuaid:part=\"2\" pdfuaid:rev=\"2024\"/>\n");
        }
        PdfProfile::PdfVt1 => {
            out.push_str("<rdf:Description xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\">");
            out.push_str("<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>");
            out.push_str("</rdf:Description>\n");
            out.push_str("<rdf:Description xmlns:pdfvtid=\"http://www.npes.org/pdfvt/ns/id/\" ");
            out.push_str("pdfvtid:GTS_PDFVTVersion=\"PDF/VT-1\" ");
            out.push_str(&format!(
                "pdfvtid:GTS_PDFVTModDate=\"{}\"/>\n",
                timestamp.as_str()
            ));
        }
        PdfProfile::Wtpdf1r => {
            push_pdf_declaration(&mut out, "http://pdfa.org/declarations/wtpdf#reuse1.0");
        }
        PdfProfile::Wtpdf1a => {
            push_pdf_declaration(
                &mut out,
                "http://pdfa.org/declarations/wtpdf#accessibility1.0",
            );
        }
        _ => {}
    }

    if let Some(lang) = lang {
        out.push_str("<rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\">");
        out.push_str("<dc:language><rdf:Bag><rdf:li>");
        out.push_str(&escape_xml_text(lang));
        out.push_str("</rdf:li></rdf:Bag></dc:language></rdf:Description>\n");
    }

    if let Some(title) = title {
        out.push_str("<rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\">");
        out.push_str("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">");
        out.push_str(&escape_xml_text(title));
        out.push_str("</rdf:li></rdf:Alt></dc:title></rdf:Description>\n");
    }

    out.push_str("</rdf:RDF>\n</x:xmpmeta>\n");
    out.push_str("<?xpacket end=\"w\"?>");
    Some(out)
}

fn push_pdf_declaration(out: &mut String, conforms_to: &str) {
    out.push_str("<rdf:Description rdf:about=\"\" xmlns:pdfd=\"http://pdfa.org/declarations/\">");
    out.push_str("<pdfd:declarations><rdf:Bag><rdf:li rdf:parseType=\"Resource\">");
    out.push_str("<pdfd:conformsTo>");
    out.push_str(&escape_xml_text(conforms_to));
    out.push_str("</pdfd:conformsTo>");
    out.push_str("</rdf:li></rdf:Bag></pdfd:declarations>");
    out.push_str("</rdf:Description>\n");
}

fn cid_encoding_cmap(old_to_new: &BTreeMap<u16, u16>) -> String {
    let entries: Vec<(u16, u16)> = old_to_new
        .iter()
        .map(|(old_gid, new_cid)| (*old_gid, *new_cid))
        .collect();

    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\n");
    out.push_str("begincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def\n");
    out.push_str("/CMapName /FullBleed-CFFSubset def\n");
    out.push_str("/CMapType 1 def\n");
    out.push_str("/WMode 0 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");

    let mut index = 0usize;
    while index < entries.len() {
        let end = (index + 100).min(entries.len());
        out.push_str(&format!("{} begincidchar\n", end - index));
        for (old_gid, new_cid) in &entries[index..end] {
            out.push_str(&format!("<{:04X}> {}\n", old_gid, new_cid));
        }
        out.push_str("endcidchar\n");
        index = end;
    }

    out.push_str("endcmap\n");
    out.push_str("CMapName currentdict /CMap defineresource pop\n");
    out.push_str("end\nend\n");
    out
}

fn to_unicode_cmap(glyph_map: &BTreeMap<u16, String>) -> String {
    let entries: Vec<(u16, String)> = glyph_map.iter().map(|(g, s)| (*g, s.clone())).collect();

    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\n");
    out.push_str("begincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n");
    out.push_str("/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");

    let mut idx = 0usize;
    while idx < entries.len() {
        let end = (idx + 100).min(entries.len());
        out.push_str(&format!("{} beginbfchar\n", end - idx));
        for (gid, s) in &entries[idx..end] {
            let mut uni = String::new();
            for ch in s.chars() {
                let code = ch as u32;
                if code <= 0xFFFF {
                    uni.push_str(&format!("{:04X}", code));
                } else {
                    let code = code - 0x1_0000;
                    let high = 0xD800 | ((code >> 10) as u32);
                    let low = 0xDC00 | (code & 0x3FF);
                    uni.push_str(&format!("{:04X}{:04X}", high, low));
                }
            }
            out.push_str(&format!("<{:04X}> <{}>\n", gid, uni));
        }
        out.push_str("endbfchar\n");
        idx = end;
    }

    out.push_str("endcmap\n");
    out.push_str("CMapName currentdict /CMap defineresource pop\n");
    out.push_str("end\nend\n");
    out
}

fn type3_to_unicode_cmap(glyph_map: &BTreeMap<u8, String>) -> String {
    let entries: Vec<(u8, String)> = glyph_map
        .iter()
        .map(|(code, value)| (*code, value.clone()))
        .collect();

    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\n");
    out.push_str("begincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /FullBleed-Type3-UCS def\n");
    out.push_str("/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<00> <FF>\nendcodespacerange\n");

    let mut index = 0usize;
    while index < entries.len() {
        let end = (index + 100).min(entries.len());
        out.push_str(&format!("{} beginbfchar\n", end - index));
        for (code, value) in &entries[index..end] {
            let mut unicode = String::new();
            for character in value.encode_utf16() {
                unicode.push_str(&format!("{:04X}", character));
            }
            out.push_str(&format!("<{:02X}> <{}>\n", code, unicode));
        }
        out.push_str("endbfchar\n");
        index = end;
    }

    out.push_str("endcmap\n");
    out.push_str("CMapName currentdict /CMap defineresource pop\n");
    out.push_str("end\nend\n");
    out
}

#[allow(dead_code)]
fn encode_cid_hex(text: &str, glyph_map: Option<&BTreeMap<u16, String>>) -> String {
    let mut out = String::new();
    out.push('<');
    for ch in text.chars() {
        let mut gid = 0;
        if let Some(map) = glyph_map {
            // Fallback: find first glyph that maps to this char.
            for (g, s) in map {
                if s.chars().next() == Some(ch) {
                    gid = *g;
                    break;
                }
            }
        }
        out.push_str(&format!("{:04X}", gid));
    }
    out.push('>');
    out
}

#[allow(dead_code)]
fn shape_text_to_glyph_map(font_data: &[u8], text: &str) -> Option<BTreeMap<u16, String>> {
    let shaped = shape_text_native(font_data, text)?;
    let mut sources = GlyphSources::default();
    sources.include(&shaped);
    Some(sources.resolved())
}

#[allow(dead_code)]
fn shape_text_to_tj(
    registry: &FontRegistry,
    font_name: &str,
    font_size: Pt,
    text: &str,
) -> Option<String> {
    let font = registry.resolve(font_name)?;
    let shaped = shape_text_native(&font.data, text)?;
    let mut out = String::new();
    shaped.append_commands(&mut out, font_size, None);
    Some(out)
}

fn synthetic_bold_ratio_millionths(stroke_width: Pt, font_size: Pt) -> u32 {
    let stroke = i128::from(stroke_width.max(Pt::ZERO).to_milli_i64());
    let size = i128::from(font_size.max(Pt::ZERO).to_milli_i64());
    if stroke == 0 || size == 0 {
        return 0;
    }
    ((stroke.saturating_mul(1_000_000) + size / 2) / size).clamp(0, i128::from(u32::MAX)) as u32
}

pub(crate) fn synthetic_glyph_paint_bounds(
    registry: &FontRegistry,
    name: &str,
    gid: u16,
    stroke_width: Pt,
    font_size: Pt,
) -> Option<[f64; 4]> {
    if gid == 0 {
        return None;
    }
    let outline = registry.glyph_outline_for_id(name, gid)?;
    let bbox = glyph_ink_bounds(
        &outline,
        synthetic_bold_ratio_millionths(stroke_width, font_size),
    );
    Some(bbox.map(serialized_real))
}

pub(crate) fn type3_glyph_paint_bounds(
    registry: &FontRegistry,
    name: &str,
    gid: u16,
) -> Option<[f64; 4]> {
    if gid == 0 {
        return None;
    }
    let outline = registry.glyph_outline_for_id(name, gid)?;
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    glyph_outline_program_observed(&outline, 0, GlyphBounds::Ink, |x, y| {
        let (x, y) = (serialized_real(x), serialized_real(y));
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x);
        bounds[3] = bounds[3].max(y);
    });
    bounds[0].is_finite().then_some(bounds)
}

fn type3_glyph_program(
    outline: &RegisteredGlyphOutline,
    synthetic_bold_millionths: u32,
) -> (String, [f32; 4], f32) {
    let (paint, bbox, width) = glyph_outline_program(outline, synthetic_bold_millionths);
    let program = format!(
        "{} 0 {} {} {} {} d1\n{}",
        fmt(width),
        fmt(bbox[0]),
        fmt(bbox[1]),
        fmt(bbox[2]),
        fmt(bbox[3]),
        paint,
    );
    (program, bbox, width)
}

fn glyph_outline_program(
    outline: &RegisteredGlyphOutline,
    synthetic_bold_millionths: u32,
) -> (String, [f32; 4], f32) {
    glyph_outline_program_observed(
        outline,
        synthetic_bold_millionths,
        GlyphBounds::Clip,
        |_, _| {},
    )
}

fn glyph_ink_bounds(outline: &RegisteredGlyphOutline, synthetic_bold_millionths: u32) -> [f32; 4] {
    glyph_outline_program_observed(
        outline,
        synthetic_bold_millionths,
        GlyphBounds::Ink,
        |_, _| {},
    )
    .1
}

enum GlyphBounds {
    Clip,
    Ink,
}

const GLYPH_MITER_LIMIT: u8 = 4;

// A stroked Form is clipped to its BBox. A radius around the control
// hull covers the stroke except for miter tips. Padding the entire hull
// by the miter limit would reject valid managed page-margin text.
struct GlyphJoins {
    radius: f64,
    tips: [f32; 4],
    first: Option<(f64, f64)>,
    incoming: Option<(f64, f64)>,
}

impl GlyphJoins {
    fn include_tip(&mut self, vertex: (f32, f32), (ax, ay): (f64, f64), (bx, by): (f64, f64)) {
        // The outer offset lines intersect on the bisector of the
        // normals. Its squared length in stroke radii is 2 / (1 + dot).
        let denominator = 1.0 + ax * bx + ay * by;
        let limit = f64::from(GLYPH_MITER_LIMIT);
        if denominator * limit * limit < 2.0 {
            return; // PDF bevels joins beyond the miter limit.
        }
        let side = if ax * by > ay * bx { 1.0 } else { -1.0 };
        let factor = side * self.radius / denominator;
        let x = f64::from(vertex.0) + (ay + by) * factor;
        let y = f64::from(vertex.1) - (ax + bx) * factor;
        self.tips[0] = self.tips[0].min(x as f32);
        self.tips[1] = self.tips[1].min(y as f32);
        self.tips[2] = self.tips[2].max(x as f32);
        self.tips[3] = self.tips[3].max(y as f32);
    }

    fn segment(&mut self, points: &[(f32, f32)], close: bool) {
        if self.radius == 0.0 {
            return;
        }
        let start = points[0];
        let end = points[points.len() - 1];
        // The first and last nonzero edges of the control polygon give
        // the endpoint tangents, including coincident Bézier controls.
        let mut edges = points.windows(2).filter_map(|pair| {
            let x = f64::from(pair[1].0) - f64::from(pair[0].0);
            let y = f64::from(pair[1].1) - f64::from(pair[0].1);
            let len = (x * x + y * y).sqrt();
            (len > 0.0).then(|| (x / len, y / len))
        });
        if let Some(outgoing) = edges.next() {
            if let Some(incoming) = self.incoming {
                self.include_tip(start, incoming, outgoing);
            } else {
                self.first = Some(outgoing);
            }
            self.incoming = Some(edges.next_back().unwrap_or(outgoing));
        }
        if close {
            if let (Some(incoming), Some(first)) = (self.incoming, self.first) {
                self.include_tip(end, incoming, first);
            }
            self.first = None;
            self.incoming = None;
        }
    }
}

fn glyph_outline_program_observed(
    outline: &RegisteredGlyphOutline,
    synthetic_bold_millionths: u32,
    bounds: GlyphBounds,
    mut point: impl FnMut(f32, f32),
) -> (String, [f32; 4], f32) {
    let scale = 1000.0 / f32::from(outline.units_per_em.max(1));
    let transform = |x: f32, y: f32| (x * scale, -y * scale);
    let mut path = String::new();
    let mut current = (0.0_f32, 0.0_f32);
    let mut contour_start = current;
    let mut bbox = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    let include = |point: (f32, f32), bbox: &mut [f32; 4]| {
        bbox[0] = bbox[0].min(point.0);
        bbox[1] = bbox[1].min(point.1);
        bbox[2] = bbox[2].max(point.0);
        bbox[3] = bbox[3].max(point.1);
    };

    let stroke_width = synthetic_bold_millionths as f32 / 1000.0;
    let radius = stroke_width * 0.5;
    // A Form can be reused at arbitrary transforms. Leave the full miter
    // envelope for the reader's clip, including rasterization at its edges.
    // Only the page-margin check needs to measure individual joins.
    let (padding, join_radius) = match bounds {
        GlyphBounds::Clip => (radius * f32::from(GLYPH_MITER_LIMIT), 0.0),
        GlyphBounds::Ink => (radius, f64::from(radius)),
    };
    let mut joins = GlyphJoins {
        radius: join_radius,
        tips: bbox,
        first: None,
        incoming: None,
    };
    for command in &outline.commands {
        match *command {
            GlyphOutlineCommand::MoveTo(x, y) => {
                current = transform(x, y);
                joins.first = None;
                joins.incoming = None;
                contour_start = current;
                include(current, &mut bbox);
                point(current.0, current.1);
                path.push_str(&format!("{} {} m\n", fmt(current.0), fmt(current.1)));
            }
            GlyphOutlineCommand::LineTo(x, y) => {
                let end = transform(x, y);
                joins.segment(&[current, end], false);
                current = end;
                include(current, &mut bbox);
                point(current.0, current.1);
                path.push_str(&format!("{} {} l\n", fmt(current.0), fmt(current.1)));
            }
            GlyphOutlineCommand::QuadTo(cx, cy, x, y) => {
                let control = transform(cx, cy);
                let end = transform(x, y);
                let c1 = (
                    current.0 + (control.0 - current.0) * (2.0 / 3.0),
                    current.1 + (control.1 - current.1) * (2.0 / 3.0),
                );
                let c2 = (
                    end.0 + (control.0 - end.0) * (2.0 / 3.0),
                    end.1 + (control.1 - end.1) * (2.0 / 3.0),
                );
                joins.segment(&[current, c1, c2, end], false);
                include(control, &mut bbox);
                include(end, &mut bbox);
                point(c1.0, c1.1);
                point(c2.0, c2.1);
                point(end.0, end.1);
                path.push_str(&format!(
                    "{} {} {} {} {} {} c\n",
                    fmt(c1.0),
                    fmt(c1.1),
                    fmt(c2.0),
                    fmt(c2.1),
                    fmt(end.0),
                    fmt(end.1),
                ));
                current = end;
            }
            GlyphOutlineCommand::CurveTo(c1x, c1y, c2x, c2y, x, y) => {
                let c1 = transform(c1x, c1y);
                let c2 = transform(c2x, c2y);
                let end = transform(x, y);
                joins.segment(&[current, c1, c2, end], false);
                include(c1, &mut bbox);
                include(c2, &mut bbox);
                include(end, &mut bbox);
                point(c1.0, c1.1);
                point(c2.0, c2.1);
                point(end.0, end.1);
                path.push_str(&format!(
                    "{} {} {} {} {} {} c\n",
                    fmt(c1.0),
                    fmt(c1.1),
                    fmt(c2.0),
                    fmt(c2.1),
                    fmt(end.0),
                    fmt(end.1),
                ));
                current = end;
            }
            GlyphOutlineCommand::Close => {
                joins.segment(&[current, contour_start], true);
                path.push_str("h\n");
                current = contour_start;
            }
        }
    }

    if !bbox[0].is_finite() {
        bbox = [0.0; 4];
    }
    if stroke_width > 0.0 {
        bbox[0] = (bbox[0] - padding).min(joins.tips[0]);
        bbox[1] = (bbox[1] - padding).min(joins.tips[1]);
        bbox[2] = (bbox[2] + padding).max(joins.tips[2]);
        bbox[3] = (bbox[3] + padding).max(joins.tips[3]);
    }
    let width = f32::from(outline.advance) * scale;
    let mut program = String::new();
    if stroke_width > 0.0 {
        // Skia's synthetic font weight is a fill plus centered outline with a
        // four-unit miter limit. Keeping it inside the shared glyph program
        // makes the expansion reusable and gives every occurrence the same
        // unhinted vector-mask raster phase.
        program.push_str(&format!(
            "0 J\n0 j\n{GLYPH_MITER_LIMIT} M\n{} w\n",
            format_fixed(i64::from(synthetic_bold_millionths), 3)
        ));
    }
    program.push_str(&path);
    program.push_str(if stroke_width > 0.0 { "B\n" } else { "f\n" });
    (program, bbox, width)
}

fn fmt(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    // `value` has already crossed the PDF serialization boundary. Multiplying
    // it by one million in Q32.32 used to saturate at 2_147_483_647, turning a
    // valid coordinate such as 2830.5 into 2147.483647. Large gradient axes are
    // common when a one-pixel border-image corner is stretched; use the exact
    // f32 value in f64 solely for bounded decimal formatting.
    let scaled = f64::from(value) * 1_000_000.0;
    let millionths = if scaled >= i64::MAX as f64 {
        i64::MAX
    } else if scaled <= i64::MIN as f64 {
        i64::MIN
    } else {
        scaled.round() as i64
    };
    format_fixed(millionths, 6)
}

pub(crate) fn serialized_real(value: f32) -> f64 {
    // Use the serialization itself, including saturation and decimal rounding.
    // Only the opt-in paint checker pays for this conversion.
    fmt(value)
        .parse()
        .expect("PDF real formatter emits a finite decimal")
}

fn format_font_units(units: i64, units_per_em: u16) -> String {
    format_fixed(font_units_fixed(units, units_per_em), 5)
}

// Integer units are 1e-5 PDF glyph units, or 1e-8 em. Both the serialized
// widths/TJ adjustments and paint-fit pen positions use this rounding.
fn font_units_fixed(units: i64, units_per_em: u16) -> i64 {
    let denominator = i128::from(units_per_em.max(1));
    let numerator = i128::from(units).saturating_mul(100_000_000);
    let rounded = if numerator >= 0 {
        (numerator + denominator / 2) / denominator
    } else {
        (numerator - denominator / 2) / denominator
    };
    rounded.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

fn format_milli(milli: i64) -> String {
    format_fixed(milli, 3)
}

fn format_fixed(value: i64, decimal_places: usize) -> String {
    if value == 0 {
        return "0".to_string();
    }
    let sign = if value < 0 { "-" } else { "" };
    let abs = value.unsigned_abs();
    let denominator = 10_u64.pow(decimal_places as u32);
    let int_part = abs / denominator;
    let frac_part = abs % denominator;
    if frac_part == 0 {
        format!("{}{}", sign, int_part)
    } else {
        let mut s = format!(
            "{}{}.{:0width$}",
            sign,
            int_part,
            frac_part,
            width = decimal_places
        );
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

fn fmt_pt(value: Pt) -> String {
    format_milli(value.to_milli_i64())
}

pub(crate) fn format_compiled_flow_pt(value: Pt) -> String {
    fmt_pt(value)
}

fn fmt_pdf_f64(value: f64, decimal_places: usize) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let scale = 10_i64.pow(decimal_places as u32) as f64;
    let scaled = value * scale;
    let fixed = if scaled >= i64::MAX as f64 {
        i64::MAX
    } else if scaled <= i64::MIN as f64 {
        i64::MIN
    } else {
        scaled.round() as i64
    };
    format_fixed(fixed, decimal_places)
}

fn filter_device_coordinate(value: Pt) -> f64 {
    f64::from(value.to_f32()) * f64::from(PDF_FILTER_RASTER_DPI) / 72.0
}

fn filter_raster_is_point_grid_aligned(
    device_x: f64,
    device_top: f64,
    pixel_width: u32,
    pixel_height: u32,
) -> bool {
    // At 300 DPI one device pixel is 6/25pt.  A tile maps to an exact
    // point-space CTM only when both dimensions and its device origin are
    // multiples of 25 pixels.  Fractional tiles retain the two-stage device
    // matrix so their image-sampling lattice remains browser-identical.
    fn aligned_coordinate(value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let rounded = value.round();
        (value - rounded).abs() < 1.0e-5
            && rounded >= i64::MIN as f64
            && rounded <= i64::MAX as f64
            && (rounded as i64).rem_euclid(25) == 0
    }

    pixel_width % 25 == 0
        && pixel_height % 25 == 0
        && aligned_coordinate(device_x)
        && aligned_coordinate(device_top)
}

/// Apply the physical sheet transform around an already compiled display list.
/// The display list stays in top-down trim coordinates, so bleed/marks and
/// rotation do not invalidate layout or variable-data binding plans.
fn wrap_page_content_for_presentation(content: String, geometry: PageGeometry) -> String {
    let extent = geometry.presentation.media_extent();
    let matrix = match geometry.presentation.orientation {
        PageOrientation::Upright => (1, 0, 0, 1, extent, extent),
        // PDF-space transform for CSS `page-orientation: rotate-left`:
        // x' = logical-height + extent - y, y' = x + extent.
        PageOrientation::RotateLeft => (0, 1, -1, 0, geometry.logical_size.height + extent, extent),
        // Mirrored counterpart: x' = y + extent,
        // y' = logical-width + extent - x.
        PageOrientation::RotateRight => (0, -1, 1, 0, extent, geometry.logical_size.width + extent),
    };
    if matrix == (1, 0, 0, 1, Pt::ZERO, Pt::ZERO) {
        return content;
    }
    let mut wrapped = String::with_capacity(content.len() + 80);
    wrapped.push_str("q\n");
    wrapped.push_str(&format!(
        "{} {} {} {} {} {} cm\n",
        matrix.0,
        matrix.1,
        matrix.2,
        matrix.3,
        fmt_pt(matrix.4),
        fmt_pt(matrix.5)
    ));
    wrapped.push_str(&content);
    if !content.ends_with('\n') {
        wrapped.push('\n');
    }
    wrapped.push_str("Q\n");
    wrapped
}

/// Preserve the device-pixel phase used by browser print pipelines.
///
/// Chromium's PDF path converts its 300-DPI print-device coordinates back to
/// points with a serialized `0.23999999` factor.  The mathematically equivalent
/// point-space scale is therefore just below one.  Keeping that minute scale,
/// anchored at the page top, prevents half-device-pixel CSS edges from landing
/// on the opposite raster row or column when both PDFs are rendered by the same
/// PDF rasterizer.  The physical-size delta is less than one part in 25 million.
fn wrap_page_content_for_print_device_phase(content: String, page_height: Pt) -> String {
    const PRINT_DEVICE_PHASE_SCALE: f64 = 0.999_999_96;

    let top_anchor = f64::from(page_height.to_f32()) * (1.0 - PRINT_DEVICE_PHASE_SCALE);
    let mut wrapped = String::with_capacity(content.len() + 80);
    wrapped.push_str("q\n0.99999996 0 0 0.99999996 0 ");
    wrapped.push_str(&format!("{top_anchor:.9}"));
    wrapped.push_str(" cm\n");
    wrapped.push_str(&content);
    if !content.ends_with('\n') {
        wrapped.push('\n');
    }
    wrapped.push_str("Q\n");
    wrapped
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else if value < 0.0 {
        0.0
    } else if value > 1.0 {
        1.0
    } else {
        value
    }
}

fn rgb_to_cmyk(color: Color) -> (f32, f32, f32, f32) {
    let r = clamp_unit(color.r);
    let g = clamp_unit(color.g);
    let b = clamp_unit(color.b);
    let k = 1.0 - r.max(g).max(b);
    if k >= 1.0 - 1e-6 {
        return (0.0, 0.0, 0.0, 1.0);
    }
    let c = (1.0 - r - k) / (1.0 - k);
    let m = (1.0 - g - k) / (1.0 - k);
    let y = (1.0 - b - k) / (1.0 - k);
    (clamp_unit(c), clamp_unit(m), clamp_unit(y), clamp_unit(k))
}

fn color_components(color: Color, space: ColorSpace) -> Vec<f32> {
    match space {
        ColorSpace::Rgb => vec![color.r, color.g, color.b],
        ColorSpace::Cmyk => {
            let (c, m, y, k) = rgb_to_cmyk(color);
            vec![c, m, y, k]
        }
    }
}

fn color_to_pdf_fill(color: Color, space: ColorSpace) -> String {
    match space {
        ColorSpace::Rgb => format!("{} {} {} rg\n", fmt(color.r), fmt(color.g), fmt(color.b)),
        ColorSpace::Cmyk => {
            let (c, m, y, k) = rgb_to_cmyk(color);
            format!("{} {} {} {} k\n", fmt(c), fmt(m), fmt(y), fmt(k))
        }
    }
}

fn color_to_pdf_stroke(color: Color, space: ColorSpace) -> String {
    match space {
        ColorSpace::Rgb => format!("{} {} {} RG\n", fmt(color.r), fmt(color.g), fmt(color.b)),
        ColorSpace::Cmyk => {
            let (c, m, y, k) = rgb_to_cmyk(color);
            format!("{} {} {} {} K\n", fmt(c), fmt(m), fmt(y), fmt(k))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{META_PAGE_PRESENTATION_KEY, Page};
    use crate::pdf_native::{Document as LoDocument, Object as LoObject};
    use crate::types::PagePresentation;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn compiled_numeric_font_shader_matches_native_shape_for_identifier_patterns() {
        let font = include_bytes!("../python/fullbleed_assets/fonts/Inter-Variable.ttf");
        let shader = CompiledNumericFontShader::new(font).expect("compiled numeric font shader");
        for (prototype_text, text) in [
            ("REFLOW-00000001-P-000", "REFLOW-00000021-P-000"),
            ("AC-00000001", "AC-00000021"),
            ("2026-08-01", "2026-08-21"),
            ("$1,211.36", "$1,833.72"),
        ] {
            let prototype = shape_text_native(font, prototype_text).expect("prototype shape");
            let compiled = shader
                .shape_variant(prototype_text, &prototype, text)
                .unwrap_or_else(|| panic!("shader-compatible text: {prototype_text} -> {text}"));
            let native = shape_text_native(font, text).expect("native shape");
            assert_eq!(compiled.commands, native.commands, "TJ parity for {text}");
            let mut compiled_glyph_map = BTreeMap::new();
            compiled.for_each_glyph_source(text, |glyph_id, value| {
                compiled_glyph_map
                    .entry(glyph_id)
                    .or_insert_with(|| value.to_string());
            });
            assert_eq!(
                &compiled_glyph_map,
                native.glyph_map.as_ref(),
                "glyph map for {text}",
            );
        }
    }

    #[test]
    fn binding_plan_compiles_coordinate_state_and_restores_its_checkpoint() {
        let document = Document {
            page_size: Size {
                width: Pt::from_f32(200.0),
                height: Pt::from_f32(120.0),
            },
            pages: vec![Page {
                commands: vec![
                    Command::SaveState,
                    Command::Translate(Pt::from_f32(12.0), Pt::from_f32(8.0)),
                    Command::MoveTo {
                        x: Pt::ZERO,
                        y: Pt::ZERO,
                    },
                    Command::LineTo {
                        x: Pt::from_f32(80.0),
                        y: Pt::ZERO,
                    },
                    Command::LineTo {
                        x: Pt::from_f32(80.0),
                        y: Pt::from_f32(24.0),
                    },
                    Command::ClosePath,
                    Command::ClipPath { evenodd: false },
                    Command::DrawString {
                        x: Pt::from_f32(4.0),
                        y: Pt::from_f32(16.0),
                        text: "{{inside}}".to_string(),
                    },
                    Command::RestoreState,
                    Command::DrawString {
                        x: Pt::from_f32(4.0),
                        y: Pt::from_f32(48.0),
                        text: "{{outside}}".to_string(),
                    },
                ],
            }],
        };
        let plan = compile_binding_plan(&document, &["inside".to_string(), "outside".to_string()])
            .expect("compile coordinate-state binding plan");
        let overlay = &plan.pages[0].overlay_page.commands;

        let inside = overlay
            .iter()
            .position(|command| {
                matches!(command, Command::DrawString { text, .. } if text == "{{inside}}")
            })
            .expect("inside binding command");
        let inside_start = overlay[..inside]
            .iter()
            .rposition(|command| matches!(command, Command::SaveState))
            .expect("inside binding state");
        let inside_program = &overlay[inside_start..inside];
        assert!(
            inside_program
                .iter()
                .any(|command| matches!(command, Command::Translate(..)))
        );
        assert!(
            inside_program
                .iter()
                .any(|command| matches!(command, Command::MoveTo { .. }))
        );
        assert!(
            inside_program
                .iter()
                .any(|command| matches!(command, Command::ClipPath { evenodd: false }))
        );

        let outside = overlay
            .iter()
            .position(|command| {
                matches!(command, Command::DrawString { text, .. } if text == "{{outside}}")
            })
            .expect("outside binding command");
        let outside_start = overlay[..outside]
            .iter()
            .rposition(|command| matches!(command, Command::SaveState))
            .expect("outside binding state");
        let outside_program = &overlay[outside_start..outside];
        assert!(
            !outside_program.iter().any(|command| matches!(
                command,
                Command::Translate(..)
                    | Command::MoveTo { .. }
                    | Command::LineTo { .. }
                    | Command::ClipPath { .. }
            )),
            "restoring the source graphics state must discard its virtual coordinate program"
        );
    }

    #[test]
    fn shaped_unicode_map_does_not_turn_spaces_into_direction_controls() {
        let font = include_bytes!("../python/fullbleed_assets/fonts/Inter-Variable.ttf");
        let shaped = shape_text_native(font, "\u{202d}Invoice 2048\u{202c}").unwrap();
        assert!(shaped.glyph_map.values().any(|source| source == " "));
        assert!(shaped.glyph_map.values().all(|source| {
            !source
                .chars()
                .any(|ch| crate::native_shape::is_default_ignorable(ch as u32))
        }));
        assert_eq!(shaped.glyphs.len(), "Invoice 2048".chars().count());
        let legacy = shape_text_to_glyph_map(font, "\u{202d}Invoice 2048\u{202c}").unwrap();
        assert_eq!(shaped.glyph_map.as_ref(), &legacy);
    }

    #[test]
    fn shaped_unicode_map_does_not_absorb_a_missing_character_into_its_neighbor() {
        let font = include_bytes!("../python/fullbleed_assets/fonts/Inter-Variable.ttf");
        let shaped = shape_text_native(font, "A\u{10ffff}B").unwrap();
        assert!(shaped.glyph_map.values().any(|source| source == "A"));
        assert!(
            shaped
                .glyph_map
                .values()
                .all(|source| !source.contains('\u{10ffff}'))
        );
    }

    #[test]
    fn shaped_unicode_map_gives_combining_marks_only_their_own_text() {
        let font = include_bytes!("../python/fullbleed_assets/fonts/Inter-Variable.ttf");
        let shaped = shape_text_native(font, "q\u{0301}").unwrap();
        assert_eq!(
            shaped.glyphs.len(),
            2,
            "fixture must contain a base and separate mark"
        );
        let mut sources: Vec<_> = shaped.glyph_map.values().map(String::as_str).collect();
        sources.sort();
        assert_eq!(sources, ["q", "\u{0301}"]);
    }

    #[test]
    fn to_unicode_cmap_handles_surrogates() {
        let mut map = BTreeMap::new();
        map.insert(3u16, "A".to_string());
        map.insert(4u16, "\u{1F600}".to_string());
        let cmap = to_unicode_cmap(&map);
        assert!(cmap.contains("<0003> <0041>"));
        assert!(cmap.contains("<0004> <D83DDE00>"));
    }

    #[test]
    fn bold_ligature_codes_preserve_aliases_and_stop_before_wrapping() {
        let mut codes = BoldLigatures::default();
        assert_eq!(codes.source(b'A'), "A");
        assert_eq!(codes.intern(42, "ffi"), Some(128));
        assert_eq!(codes.intern(42, "fi"), Some(129));
        assert_eq!(codes.intern(43, "ffi"), Some(130));
        for n in 3..128 {
            assert_eq!(codes.intern(n, "ff"), Some(n as u8 + 128));
        }
        assert_eq!(codes.intern(1, "fl"), None);
        assert_eq!(codes.intern(42, "ffi"), Some(128));
        assert_eq!(codes.source(128), "ffi");
        assert_eq!(codes.source(129), "fi");
        assert_eq!(codes.source(255), "ff");
    }

    #[test]
    fn type3_to_unicode_cmap_uses_single_byte_source_codes() {
        let map = BTreeMap::from([(0x2cu8, "A".to_string()), (0xfbu8, "\u{1F600}".to_string())]);
        let cmap = type3_to_unicode_cmap(&map);
        assert!(cmap.contains("<00> <FF>"));
        assert!(cmap.contains("<2C> <0041>"));
        assert!(cmap.contains("<FB> <D83DDE00>"));
    }

    #[test]
    fn orphan_definition_parts_are_normalized_into_list_items_in_source_order() {
        let record = |role: &str| TagRecord {
            page_index: 0,
            content_stream: TagContentStream::Page,
            mcid: Some(0),
            role: role.to_string(),
            alt: None,
            actual_text: None,
            scope: None,
            parent: None,
            column_span: None,
            row_span: None,
            table_semantics: None,
            table_document: 0,
            structure_id: None,
            list_numbering: None,
            html_figure_group: false,
            link_source: None,
            group_source: None,
            destination_sources: Vec::new(),
        };
        let normalized = normalize_definition_list_structure(vec![
            record("P"),
            record("Lbl"),
            record("LBody"),
            record("Lbl"),
            record("LBody"),
            record("P"),
        ]);

        assert_eq!(
            normalized
                .iter()
                .map(|record| record.role.as_str())
                .collect::<Vec<_>>(),
            vec!["P", "L", "LI", "Lbl", "LBody", "LI", "Lbl", "LBody", "P"]
        );
        assert_eq!(normalized[1].parent, None);
        assert_eq!(normalized[2].parent, Some(1));
        assert_eq!(normalized[3].parent, Some(2));
        assert_eq!(normalized[4].parent, Some(2));
        assert_eq!(normalized[5].parent, Some(1));
        assert_eq!(normalized[6].parent, Some(5));
        assert_eq!(normalized[7].parent, Some(5));
        assert_eq!(normalized[8].parent, None);
    }

    #[test]
    fn cff_subset_encoding_cmap_maps_original_codes_to_dense_cids() {
        let map = BTreeMap::from([(0u16, 0u16), (42u16, 1u16), (8192u16, 2u16)]);
        let cmap = cid_encoding_cmap(&map);
        assert!(cmap.contains("/CMapType 1 def"));
        assert!(cmap.contains("<002A> 1"));
        assert!(cmap.contains("<2000> 2"));
    }

    #[test]
    fn floating_pdf_values_keep_sub_milli_precision() {
        assert_eq!(fmt(252.0 / 255.0), "0.988235");
        assert_eq!(fmt(183.0 / 255.0), "0.717647");
        assert_eq!(fmt(1.0), "1");
        assert_eq!(fmt(2830.5), "2830.5");
        assert_eq!(fmt(-2830.5), "-2830.5");
    }

    #[test]
    fn hard_conic_pdf_lowering_tessellates_wide_bands() {
        let red = Color::rgb(1.0, 0.0, 0.0);
        let green = Color::rgb(0.0, 1.0, 0.0);
        let blue = Color::rgb(0.0, 0.0, 1.0);
        let white = Color::rgb(1.0, 1.0, 1.0);
        let mut stops = Vec::new();
        for (start, end, color) in [
            (0.0, 0.25, red),
            (0.25, 0.5, green),
            (0.5, 0.75, blue),
            (0.75, 1.0, white),
        ] {
            stops.push(ShadingStop {
                offset: start,
                color,
                alpha: 1.0,
            });
            stops.push(ShadingStop {
                offset: end,
                color,
                alpha: 1.0,
            });
        }
        let doc = one_page_document(vec![Command::ShadingFill(Shading::Conic {
            center_x: 100.0,
            center_y: 100.0,
            radius: 142.0,
            start_angle_deg: 0.0,
            stops,
            hard_stops: true,
        })]);

        let bytes = document_to_pdf(&doc).expect("render hard conic pdf");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"h\nf\n"), 4);
        assert_eq!(count_token(&content, b" l\n"), 12);
    }

    #[test]
    fn vector_mask_compiler_keeps_axial_hard_stops_and_smooth_other_shaders() {
        let axial_hard_stop = vec![Command::ShadingFill(Shading::Axial {
            x0: 0.0,
            y0: 10.0,
            x1: 20.0,
            y1: 10.0,
            stops: vec![
                ShadingStop {
                    offset: 0.5,
                    color: Color::BLACK,
                    alpha: 1.0,
                },
                ShadingStop {
                    offset: 0.5,
                    color: Color::BLACK,
                    alpha: 0.0,
                },
            ],
        })];
        let axial_repeating = vec![Command::ShadingFill(Shading::Axial {
            x0: 0.0,
            y0: 10.0,
            x1: 20.0,
            y1: 10.0,
            stops: vec![
                ShadingStop {
                    offset: 0.25,
                    color: Color::BLACK,
                    alpha: 1.0,
                },
                ShadingStop {
                    offset: 0.25,
                    color: Color::BLACK,
                    alpha: 0.0,
                },
                ShadingStop {
                    offset: 0.75,
                    color: Color::BLACK,
                    alpha: 0.0,
                },
                ShadingStop {
                    offset: 0.75,
                    color: Color::BLACK,
                    alpha: 1.0,
                },
            ],
        })];
        let radial = |stops| {
            Command::ShadingFill(Shading::Radial {
                x0: 10.0,
                y0: 10.0,
                r0: 0.0,
                x1: 10.0,
                y1: 10.0,
                r1: 20.0,
                stops,
                hard_stops: false,
            })
        };
        let smooth = vec![radial(vec![
            ShadingStop {
                offset: 0.0,
                color: Color::BLACK,
                alpha: 1.0,
            },
            ShadingStop {
                offset: 1.0,
                color: Color::BLACK,
                alpha: 0.0,
            },
        ])];
        let discontinuous = vec![radial(vec![
            ShadingStop {
                offset: 0.5,
                color: Color::BLACK,
                alpha: 1.0,
            },
            ShadingStop {
                offset: 0.5,
                color: Color::BLACK,
                alpha: 0.0,
            },
        ])];

        let axial = vector_alpha_mask_commands(&axial_hard_stop).expect("compiled axial mask");
        let Command::ShadingFill(Shading::Axial { x0, x1, .. }) = &axial[0] else {
            panic!("expected axial mask shader");
        };
        assert!((*x0 - 0.24).abs() <= 1.0e-6);
        assert!((*x1 - 20.24).abs() <= 1.0e-6);
        assert!(vector_alpha_mask_commands(&axial_repeating).is_none());
        assert!(
            vector_alpha_mask_commands(&[axial_hard_stop[0].clone(), axial_hard_stop[0].clone(),])
                .is_none()
        );
        assert!(vector_alpha_mask_commands(&smooth).is_some());
        assert!(vector_alpha_mask_commands(&discontinuous).is_none());
    }

    #[test]
    fn masked_filter_form_specializes_raster_to_outer_device_phase() {
        let width = Pt::from_f32(112.5);
        let height = Pt::from_f32(60.0);
        let filtered_content = "phase-filter-content".to_string();
        let masked_source = "phase-masked-source".to_string();
        let mask = "phase-mask".to_string();
        let mut filter = crate::flowable::PaintFilterSpec::identity();
        filter
            .operations
            .push(crate::flowable::PaintFilterOperation::Blur(Pt::from_f32(
                6.75,
            )));
        let doc = Document {
            page_size: Size {
                width: Pt::from_f32(150.0),
                height: Pt::from_f32(102.0),
            },
            pages: vec![Page {
                commands: vec![
                    Command::DefineForm {
                        resource_id: filtered_content.clone(),
                        width,
                        height,
                        commands: vec![
                            Command::SetFillColor(Color::rgb(0.83, 0.18, 0.18)),
                            Command::DrawRect {
                                x: Pt::ZERO,
                                y: Pt::ZERO,
                                width,
                                height,
                            },
                        ],
                    },
                    Command::DefineIsolatedForm {
                        resource_id: masked_source.clone(),
                        width,
                        height,
                        commands: vec![Command::DrawFilteredForm {
                            x: Pt::ZERO,
                            y: Pt::ZERO,
                            width,
                            height,
                            resource_id: filtered_content,
                            filter,
                            css_shadow: false,
                        }],
                    },
                    Command::DefineForm {
                        resource_id: mask.clone(),
                        width,
                        height,
                        commands: vec![Command::DrawRect {
                            x: Pt::ZERO,
                            y: Pt::ZERO,
                            width,
                            height,
                        }],
                    },
                    Command::DrawMaskedForm {
                        x: Pt::from_f32(18.75),
                        y: Pt::from_f32(23.25),
                        width,
                        height,
                        resource_id: masked_source,
                        layers: vec![crate::canvas::CompiledMaskLayer {
                            resource_id: mask,
                            mode: crate::flowable::MaskMode::Alpha,
                            composite: crate::flowable::MaskComposite::Add,
                        }],
                    },
                ],
            }],
        };

        let bytes = document_to_pdf(&doc).expect("render phase-specialized masked filter");
        assert!(
            bytes
                .windows(b"/Width 469 /Height 251".len())
                .any(|window| window == b"/Width 469 /Height 251")
        );
    }

    #[test]
    fn font_units_serialize_without_thousand_em_rounding() {
        assert_eq!(format_font_units(1401, 2048), "684.08203");
        assert_eq!(format_font_units(36, 2048), "17.57813");
        assert_eq!(format_font_units(-36, 2048), "-17.57813");
    }

    fn one_page_document(commands: Vec<Command>) -> Document {
        Document {
            page_size: Size::a4(),
            pages: vec![Page { commands }],
        }
    }

    #[test]
    fn page_content_keeps_browser_print_device_phase_top_anchored() {
        let doc = Document {
            page_size: Size {
                width: Pt::from_f32(390.0),
                height: Pt::from_f32(150.0),
            },
            pages: vec![Page {
                commands: vec![Command::DrawRect {
                    x: Pt::from_f32(12.0),
                    y: Pt::from_f32(12.0),
                    width: Pt::from_f32(117.0),
                    height: Pt::from_f32(123.0),
                }],
            }],
        };

        let bytes = document_to_pdf(&doc).expect("render phase-preserving pdf");
        let content = page_content_bytes(&bytes);
        assert!(content.starts_with(b"q\n0.99999996 0 0 0.99999996 0 0.000006000 cm\n"));
        assert!(content.ends_with(b"Q\n\n"));
    }

    #[test]
    fn filtered_raster_lowers_points_back_to_print_device_coordinates() {
        assert!((filter_device_coordinate(Pt::from_f32(132.0)) - 550.0).abs() < 1.0e-4);
        assert!((filter_device_coordinate(Pt::from_f32(7.2)) - 30.0).abs() < 1.0e-4);
        assert!(filter_raster_is_point_grid_aligned(0.0, 200.0, 750, 300));
        assert!(!filter_raster_is_point_grid_aligned(0.0, 0.0, 757, 476));
        assert!(!filter_raster_is_point_grid_aligned(30.0, 63.0, 475, 182));
    }

    #[test]
    fn page_presentation_geometry_is_virtualized_after_layout() {
        let logical = Size {
            width: Pt::from_f32(78.0),
            height: Pt::from_f32(120.0),
        };
        let presentation = PagePresentation {
            bleed: Pt::from_f32(9.0),
            marks: crate::types::PageMarks {
                crop: true,
                cross: false,
            },
            orientation: PageOrientation::RotateLeft,
        };
        let page = Page {
            commands: vec![Command::Meta {
                key: META_PAGE_PRESENTATION_KEY.to_string(),
                value: presentation.encode(),
            }],
        };
        let geometry = PageGeometry::for_page(&page, logical);
        assert_eq!(geometry.logical_size, logical);
        assert_eq!(geometry.media_size.width, Pt::from_f32(138.0));
        assert_eq!(geometry.media_size.height, Pt::from_f32(96.0));
        let wrapped = wrap_page_content_for_presentation("0 0 m\n".to_string(), geometry);
        assert!(wrapped.contains("0 1 -1 0 129 9 cm"));
        assert_eq!(
            page_box_entries(PdfProfile::None, geometry),
            " /TrimBox [9 9 129 87] /BleedBox [0 0 138 96] /CropBox [0 0 138 96]"
        );
    }

    #[test]
    fn gradient_stitching_preserves_discontinuity_without_empty_subdomains() {
        let red = Color::rgb(1.0, 0.0, 0.0);
        let green = Color::rgb(0.0, 1.0, 0.0);
        let blue = Color::rgb(0.0, 0.0, 1.0);
        let stops = [
            (0.0, red),
            (0.5, red),
            (0.5, green),
            (0.5, blue),
            (1.0, blue),
        ]
        .map(|(offset, color)| ShadingStop {
            offset,
            color,
            alpha: 1.0,
        });
        let (objects, function, next) =
            build_gradient_function_objects(&stops, 10, ColorSpace::Rgb);
        assert_eq!((objects.len(), function, next), (3, 12, 13));
        assert!(objects[0].contains("/C0 [1 0 0] /C1 [1 0 0]"));
        assert!(objects[1].contains("/C0 [0 0 1] /C1 [0 0 1]"));
        assert!(objects[2].contains("/Functions [10 0 R 11 0 R] /Bounds [0.5] /Encode [0 1 0 1]"));
    }

    #[test]
    fn gradient_stitching_coalesces_offsets_at_serialized_precision() {
        let stops = [
            (0.0, Color::BLACK),
            (0.49999997, Color::rgb(1.0, 0.0, 0.0)),
            (0.50000006, Color::rgb(0.0, 1.0, 0.0)),
            (1.0, Color::rgb(0.0, 0.0, 1.0)),
        ]
        .map(|(offset, color)| ShadingStop {
            offset,
            color,
            alpha: 1.0,
        });
        let (objects, _, _) = build_gradient_function_objects(&stops, 10, ColorSpace::Rgb);
        assert_eq!(objects.len(), 3);
        assert!(objects[0].contains("/C0 [0 0 0] /C1 [1 0 0]"));
        assert!(objects[1].contains("/C0 [0 1 0] /C1 [0 0 1]"));
        assert!(objects[2].contains("/Bounds [0.5]"));
    }

    #[test]
    fn gradient_stitching_preserves_endpoint_colors() {
        let red = Color::rgb(1.0, 0.0, 0.0);
        let blue = Color::rgb(0.0, 0.0, 1.0);
        let start = [(0.0, red), (0.0, blue), (1.0, blue)].map(|(offset, color)| ShadingStop {
            offset,
            color,
            alpha: 1.0,
        });
        let (objects, _, _) = build_gradient_function_objects(&start, 10, ColorSpace::Rgb);
        assert_eq!(objects.len(), 1);
        assert!(objects[0].contains("/C0 [0 0 1] /C1 [0 0 1]"));
        let end =
            [(0.0, red), (1.0, red), (1.0, blue), (1.0, blue)].map(|(offset, color)| ShadingStop {
                offset,
                color,
                alpha: 1.0,
            });
        let (objects, _, _) = build_gradient_function_objects(&end, 10, ColorSpace::Rgb);
        assert_eq!(objects.len(), 3);
        assert!(objects[0].contains("/C0 [1 0 0] /C1 [1 0 0]"));
        assert!(objects[1].contains("/C0 [0 0 1] /C1 [0 0 1]"));
        assert!(objects[2].contains("/Bounds [1]"));
    }

    #[test]
    fn shading_coordinates_are_serialized_in_pdf_bottom_up_space() {
        let shading = Shading::Axial {
            x0: 10.0,
            y0: 20.0,
            x1: 30.0,
            y1: 40.0,
            stops: vec![
                ShadingStop {
                    offset: 0.0,
                    color: Color::BLACK,
                    alpha: 1.0,
                },
                ShadingStop {
                    offset: 1.0,
                    color: Color::rgb(1.0, 1.0, 1.0),
                    alpha: 1.0,
                },
            ],
        };

        let (objects, _, _) =
            shading_to_objects(&shading, 10, Pt::from_f32(100.0), ColorSpace::Rgb);
        let dictionary = objects.last().expect("shading dictionary");
        assert!(dictionary.contains("/Coords [10 80 30 60]"));
        assert!(!dictionary.contains("/Matrix"));
    }

    #[test]
    fn radial_terminal_color_has_a_nonempty_pdf_interval() {
        let shading = Shading::Radial {
            x0: 10.0,
            y0: 20.0,
            r0: 5.0,
            x1: 12.0,
            y1: 22.0,
            r1: 20.0,
            stops: [
                (0.0, Color::BLACK),
                (0.5, Color::rgb(1.0, 0.0, 0.0)),
                (1.0, Color::rgb(1.0, 0.0, 0.0)),
                (1.0, Color::rgb(0.0, 0.0, 1.0)),
            ]
            .map(|(offset, color)| ShadingStop {
                offset,
                color,
                alpha: 1.0,
            })
            .to_vec(),
            hard_stops: false,
        };
        for color_space in [ColorSpace::Rgb, ColorSpace::Cmyk] {
            let (objects, _, _) =
                shading_to_objects(&shading, 10, Pt::from_f32(100.0), color_space);
            let function = &objects[objects.len() - 2];
            assert!(function.contains("/FunctionType 3 /Domain [0 2]"));
            assert!(function.contains("/Bounds [0.5 1]"));
            assert!(
                objects
                    .last()
                    .unwrap()
                    .contains("/Coords [10 80 5 14 76 35] /Domain [0 2]")
            );
        }
    }

    #[test]
    fn radial_smooth_gradient_keeps_its_original_domain_and_geometry() {
        let shading = Shading::Radial {
            x0: 50.0,
            y0: 50.0,
            r0: 0.0,
            x1: 50.0,
            y1: 50.0,
            r1: 30.0,
            stops: [(0.0, Color::BLACK), (1.0, Color::rgb(0.0, 0.0, 1.0))]
                .map(|(offset, color)| ShadingStop {
                    offset,
                    color,
                    alpha: 1.0,
                })
                .to_vec(),
            hard_stops: false,
        };
        let (objects, _, _) =
            shading_to_objects(&shading, 10, Pt::from_f32(100.0), ColorSpace::Rgb);
        assert_eq!(objects.len(), 2);
        assert!(
            objects
                .last()
                .unwrap()
                .contains("/Coords [50 50 0 50 50 30] /Function")
        );
        assert!(
            !objects
                .iter()
                .any(|object| object.contains("/Domain [0 2]"))
        );
    }

    #[test]
    fn radial_terminal_alpha_gets_its_own_extended_domain() {
        let shading = Shading::Radial {
            x0: 50.0,
            y0: 50.0,
            r0: 0.0,
            x1: 50.0,
            y1: 50.0,
            r1: 30.0,
            stops: [(0.0, 1.0), (1.0, 1.0), (1.0, 0.25)]
                .map(|(offset, alpha)| ShadingStop {
                    offset,
                    alpha,
                    color: Color::rgb(1.0, 0.0, 0.0),
                })
                .to_vec(),
            hard_stops: false,
        };
        let (color, _, _) = shading_to_objects(
            &premultiplied_color_shading(&shading),
            10,
            Pt::from_f32(100.0),
            ColorSpace::Rgb,
        );
        let (mask, _, _) = shading_to_objects(
            &alpha_only_shading(&shading),
            10,
            Pt::from_f32(100.0),
            ColorSpace::Rgb,
        );
        assert!(
            color
                .last()
                .unwrap()
                .contains("/Coords [50 50 0 50 50 30] /Function")
        );
        assert!(
            mask.last()
                .unwrap()
                .contains("/Coords [50 50 0 50 50 60] /Domain [0 2]")
        );
        assert!(
            mask.iter()
                .any(|object| object.contains("/C0 [0.25 0.25 0.25] /C1 [0.25 0.25 0.25]"))
        );
    }

    #[test]
    fn radial_terminal_extension_never_creates_a_negative_radius() {
        let shading = Shading::Radial {
            x0: 50.0,
            y0: 50.0,
            r0: 10.0,
            x1: 50.0,
            y1: 50.0,
            r1: 3.0,
            stops: [
                (0.0, Color::BLACK),
                (1.0, Color::BLACK),
                (1.0, Color::rgb(0.0, 0.0, 1.0)),
            ]
            .map(|(offset, color)| ShadingStop {
                offset,
                color,
                alpha: 1.0,
            })
            .to_vec(),
            hard_stops: false,
        };
        let (objects, _, _) =
            shading_to_objects(&shading, 10, Pt::from_f32(100.0), ColorSpace::Rgb);
        assert!(
            objects
                .last()
                .unwrap()
                .contains("/Coords [50 50 10 50 50 3] /Function")
        );
        assert!(
            !objects
                .iter()
                .any(|object| object.contains("/Domain [0 2]"))
        );
    }

    #[test]
    fn translucent_shading_uses_a_luminosity_soft_mask() {
        let shading = Shading::Axial {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 0.0,
            stops: vec![
                ShadingStop {
                    offset: 0.0,
                    color: Color::rgb(1.0, 0.0, 0.0),
                    alpha: 0.0,
                },
                ShadingStop {
                    offset: 1.0,
                    color: Color::rgb(1.0, 0.0, 0.0),
                    alpha: 1.0,
                },
            ],
        };
        let doc = one_page_document(vec![Command::ShadingFill(shading)]);

        let bytes = document_to_pdf(&doc).expect("render translucent shading");
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/SMask << /S /Luminosity"));
        assert!(pdf.contains("/Group << /S /Transparency /CS /DeviceRGB"));
        assert!(pdf.contains("/MaskSh sh"));
        assert!(pdf.contains(" gs\n/Sh"));
    }

    #[test]
    fn filtered_form_is_rasterized_into_an_alpha_image() {
        let size = Size {
            width: Pt::from_f32(40.0),
            height: Pt::from_f32(40.0),
        };
        let mut filter = crate::flowable::PaintFilterSpec::identity();
        filter.brightness = 0.5;
        let doc = Document {
            page_size: size,
            pages: vec![Page {
                commands: vec![
                    Command::DefineForm {
                        resource_id: "filtered".to_string(),
                        width: size.width,
                        height: size.height,
                        commands: vec![
                            Command::SetFillColor(Color::rgb(1.0, 0.0, 0.0)),
                            Command::DrawRect {
                                x: Pt::from_f32(10.0),
                                y: Pt::from_f32(10.0),
                                width: Pt::from_f32(20.0),
                                height: Pt::from_f32(20.0),
                            },
                        ],
                    },
                    Command::DrawFilteredForm {
                        x: Pt::ZERO,
                        y: Pt::ZERO,
                        width: size.width,
                        height: size.height,
                        resource_id: "filtered".to_string(),
                        filter,
                        css_shadow: false,
                    },
                ],
            }],
        };

        let bytes = document_to_pdf(&doc).expect("render filtered form");
        let pdf = String::from_utf8_lossy(&bytes);
        let content_bytes = page_content_bytes(&bytes);
        let content = String::from_utf8_lossy(&content_bytes);
        assert!(pdf.contains("/Subtype /Image"));
        assert!(pdf.contains("/SMask"));
        assert!(content.contains("/Im"));
        assert!(content.contains("0.24 0 0 -0.24 0 40 cm"));
    }

    #[test]
    fn synthetic_bold_emits_fill_stroke_for_one_text_run() {
        let doc = one_page_document(vec![
            Command::SetFontName("Helvetica".to_string()),
            Command::SetFontSize(Pt::from_f32(12.0)),
            Command::SaveState,
            Command::SetLineWidth(Pt::from_f32(0.5)),
            Command::SetTextRenderingMode(2),
            Command::DrawString {
                x: Pt::from_f32(10.0),
                y: Pt::from_f32(20.0),
                text: "Bold".to_string(),
            },
            Command::RestoreState,
        ]);
        let bytes = document_to_pdf(&doc).expect("render synthetic bold pdf");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"2 Tr"), 1);
        assert_eq!(count_token(&content, b"(Bold) Tj"), 1);
    }

    #[test]
    fn pdf_emitter_restores_tracked_font_size_after_graphics_scope() {
        let doc = one_page_document(vec![
            Command::SaveState,
            Command::SetFontSize(Pt::from_f32(9.0)),
            Command::DrawString {
                x: Pt::from_f32(10.0),
                y: Pt::from_f32(20.0),
                text: "Scoped".to_string(),
            },
            Command::RestoreState,
            Command::DrawString {
                x: Pt::from_f32(10.0),
                y: Pt::from_f32(40.0),
                text: "Default".to_string(),
            },
        ]);

        let bytes = document_to_pdf(&doc).expect("render state-restoring pdf");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"/F1 9 Tf"), 1);
        assert_eq!(count_token(&content, b"/F1 12 Tf"), 1);
    }

    #[test]
    fn transformed_text_emits_an_extractable_text_matrix() {
        let doc = one_page_document(vec![
            Command::SetFontName("Helvetica".to_string()),
            Command::SetFontSize(Pt::from_f32(12.0)),
            Command::DrawStringTransformed {
                x: Pt::from_f32(10.0),
                y: Pt::from_f32(60.0),
                text: "Italic".to_string(),
                m00: 1.0,
                m01: 0.0,
                m10: 0.25,
                m11: 1.0,
            },
        ]);
        let bytes = document_to_pdf(&doc).expect("render transformed text pdf");
        let content = page_content_bytes(&bytes);

        assert_eq!(count_token(&content, b"1 0 0.25 1 10 60 Tm"), 1);
        assert_eq!(count_token(&content, b"(Italic) Tj"), 1);
    }

    #[test]
    fn css_translation_converts_the_top_down_y_axis_to_pdf_user_space() {
        let doc = one_page_document(vec![Command::Translate(
            Pt::from_f32(10.0),
            Pt::from_f32(20.0),
        )]);
        let bytes = document_to_pdf(&doc).expect("render translated pdf");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"1 0 0 1 10 -20 cm"), 1);
    }

    #[test]
    fn affine_matrix_converts_the_top_down_y_axis_to_pdf_user_space() {
        let doc = one_page_document(vec![Command::ConcatMatrix {
            a: 1.0,
            b: 2.0,
            c: 3.0,
            d: 4.0,
            e: Pt::from_f32(10.0),
            f: Pt::from_f32(20.0),
        }]);
        let bytes = document_to_pdf(&doc).expect("render affine pdf");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"1 -2 -3 4 10 -20 cm"), 1);
    }

    fn count_token(bytes: &[u8], token: &[u8]) -> usize {
        if token.is_empty() || bytes.len() < token.len() {
            return 0;
        }
        bytes.windows(token.len()).filter(|w| *w == token).count()
    }

    fn page_content_bytes(bytes: &[u8]) -> Vec<u8> {
        let doc = LoDocument::load_mem(bytes).expect("load pdf");
        let mut out = Vec::new();
        for (_, page_id) in doc.get_pages() {
            let content = doc.get_page_content(page_id).expect("page content");
            out.extend_from_slice(&content);
            out.push(b'\n');
        }
        out
    }

    fn count_page_content_token(bytes: &[u8], token: &[u8]) -> usize {
        let content = page_content_bytes(bytes);
        count_token(&content, token)
    }

    fn first_page_content_filter(bytes: &[u8]) -> Option<Vec<u8>> {
        let doc = LoDocument::load_mem(bytes).expect("load pdf");
        let page_id = *doc
            .get_pages()
            .values()
            .next()
            .expect("at least one page expected");
        let page = doc
            .get_object(page_id)
            .and_then(LoObject::as_dict)
            .expect("page dict");
        let contents = page.get(b"Contents").expect("page contents");
        let content_id = match contents {
            LoObject::Reference(id) => *id,
            LoObject::Array(arr) => arr
                .first()
                .and_then(|o| o.as_reference().ok())
                .expect("content array has reference"),
            _ => panic!("unsupported page contents object"),
        };
        let stream = doc
            .get_object(content_id)
            .and_then(LoObject::as_stream)
            .expect("content stream");
        match stream.dict.get(b"Filter") {
            Ok(LoObject::Name(name)) => Some(name.clone()),
            Ok(LoObject::Array(arr)) => arr
                .first()
                .and_then(|o| o.as_name().ok())
                .map(|n| n.to_vec()),
            _ => None,
        }
    }

    fn temp_log_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "fullbleed_{tag}_{}_{}.jsonl",
            std::process::id(),
            nanos
        ))
    }

    fn repo_font_path(file_name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("python")
            .join("fullbleed_assets")
            .join("fonts")
            .join(file_name)
    }

    fn text_page(font_name: &str, text: &str) -> Document {
        one_page_document(vec![
            Command::SetFontName(font_name.to_string()),
            Command::SetFontSize(Pt::from_f32(11.0)),
            Command::DrawString {
                x: Pt::from_f32(72.0),
                y: Pt::from_f32(88.0),
                text: text.to_string(),
            },
        ])
    }

    #[test]
    fn pdfx4_requires_output_intent() {
        let doc = one_page_document(vec![]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfX4;

        let err = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect_err("pdfx4 should fail without output intent");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("output_intent"));
    }

    #[test]
    fn pdfx4_emits_required_tokens() {
        let doc = one_page_document(vec![]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfX4;
        options.document_title = Some("Print specimen".into());
        options.document_timestamp = Some("2026-09-30T00:00:00Z".parse().unwrap());
        options.output_intent = Some(OutputIntent::new(
            crate::icc::tests::structural_fixture(),
            3,
            "sRGB IEC61966-2.1",
            Some("sRGB".to_string()),
        ));

        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options).unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/OutputIntents"));
        assert!(pdf.contains("/S /GTS_PDFX"));
        assert!(pdf.contains("/TrimBox"));
        assert!(pdf.contains("/BleedBox"));
        assert!(pdf.contains("/CropBox"));
        assert!(pdf.contains("/Trapped /False"));
        assert!(pdf.contains("/GTS_PDFXVersion (PDF/X-4)"));
    }

    #[test]
    fn pdfa_variants_require_output_intent_and_emit_identification_xmp() {
        let doc = one_page_document(vec![]);
        for (profile, part_token, conformance_token, header_token) in [
            (
                PdfProfile::PdfA1a,
                "pdfaid:part=\"1\"",
                Some("pdfaid:conformance=\"A\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA1b,
                "pdfaid:part=\"1\"",
                Some("pdfaid:conformance=\"B\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA2a,
                "pdfaid:part=\"2\"",
                Some("pdfaid:conformance=\"A\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA2b,
                "pdfaid:part=\"2\"",
                Some("pdfaid:conformance=\"B\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA2u,
                "pdfaid:part=\"2\"",
                Some("pdfaid:conformance=\"U\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA3a,
                "pdfaid:part=\"3\"",
                Some("pdfaid:conformance=\"A\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA3b,
                "pdfaid:part=\"3\"",
                Some("pdfaid:conformance=\"B\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA3u,
                "pdfaid:part=\"3\"",
                Some("pdfaid:conformance=\"U\""),
                "%PDF-1.7",
            ),
            (
                PdfProfile::PdfA4,
                "pdfaid:part=\"4\"",
                Some("pdfaid:rev=\"2020\""),
                "%PDF-2.0",
            ),
            (
                PdfProfile::PdfA4e,
                "pdfaid:part=\"4\"",
                Some("pdfaid:conformance=\"E\""),
                "%PDF-2.0",
            ),
            (
                PdfProfile::PdfA4f,
                "pdfaid:part=\"4\"",
                Some("pdfaid:conformance=\"F\""),
                "%PDF-2.0",
            ),
        ] {
            let mut missing = PdfOptions::default();
            missing.pdf_profile = profile;
            let err = document_to_pdf_with_metrics_and_registry(&doc, None, None, &missing)
                .expect_err("pdf/a profile should require output intent");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            assert!(err.to_string().contains(profile.as_str()));

            let mut options = PdfOptions::default();
            options.pdf_profile = profile;
            options.document_title = Some("PDF/A seed".to_string());
            options.output_intent = Some(OutputIntent::new(
                vec![0x00, 0x01, 0x02],
                3,
                "sRGB IEC61966-2.1",
                Some("sRGB".to_string()),
            ));

            let bytes =
                document_to_pdf_with_metrics_and_registry(&doc, None, None, &options).unwrap();
            let pdf = String::from_utf8_lossy(&bytes);
            assert!(pdf.starts_with(header_token));
            assert!(pdf.contains(part_token));
            if let Some(token) = conformance_token {
                assert!(pdf.contains(token));
            }
            if profile.is_pdfa4_family() {
                let trailer = pdf
                    .rsplit("trailer\n")
                    .next()
                    .expect("pdf should contain a trailer");
                assert!(!trailer.contains(" /Info "));
                if profile == PdfProfile::PdfA4 {
                    assert!(!pdf.contains("pdfaid:conformance"));
                }
            }
            if profile == PdfProfile::PdfA4f {
                assert!(pdf.contains("/EmbeddedFiles"));
                assert!(pdf.contains("/Type /Filespec"));
                assert!(pdf.contains("/Type /EmbeddedFile"));
                assert!(pdf.contains("/AFRelationship /Data"));
                assert!(pdf.contains("/AF ["));
            }
            assert!(pdf.contains("/Type /Metadata /Subtype /XML"));
            assert!(pdf.contains("/S /GTS_PDFA1"));
            assert!(pdf.contains("/ID [<"));
        }
    }

    #[test]
    fn explicit_glyph_run_emits_embedded_type3_outline_font() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");
        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let glyph_id = registry.map_glyph_id_for_char(&inter_name, 'A');
        assert_ne!(glyph_id, 0);
        let advance = Pt::from_f32(21.0).mul_ratio(
            i32::from(registry.glyph_advance(&inter_name, glyph_id)),
            1000,
        );
        let doc = one_page_document(vec![
            Command::SetFontName(inter_name),
            Command::SetFontSize(Pt::from_f32(21.0)),
            Command::DrawGlyphRun {
                x: Pt::from_f32(13.5),
                y: Pt::from_f32(45.0),
                glyph_ids: vec![glyph_id],
                advances: vec![(advance, Pt::ZERO)],
                m00: 1.0,
                m01: 0.0,
                m10: 0.0,
                m11: 1.0,
            },
        ]);

        let bytes = document_to_pdf_with_metrics_and_registry(
            &doc,
            None,
            Some(&registry),
            &PdfOptions::default(),
        )
        .expect("render type3 glyph run");
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/Subtype /Type3"));
        assert!(pdf.contains("/FontMatrix [0.001 0 0 -0.001 0 0]"));
        assert!(pdf.contains("/CharProcs << /.notdef"));
        assert!(pdf.contains(&format!("/g{:04X}", glyph_id)));
        assert!(pdf.contains("/T3F1 "));
    }

    #[test]
    fn pdfua1_synthetic_bold_keeps_one_logical_text_copy() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");
        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let glyph_id = registry.map_glyph_id_for_char(&inter_name, 'A');
        let advance = Pt::from_f32(21.0).mul_ratio(
            i32::from(registry.glyph_advance(&inter_name, glyph_id)),
            1000,
        );
        let doc = one_page_document(vec![
            Command::BeginTag {
                role: "P".to_string(),
                mcid: Some(0),
                alt: None,
                scope: None,
                table_id: None,
                col_index: None,
                group_only: false,
                column_span: None,
                row_span: None,
                table_semantics: None,
            },
            Command::SetFontName(inter_name),
            Command::SetFontSize(Pt::from_f32(21.0)),
            Command::DrawSyntheticBoldGlyphRun {
                x: Pt::from_f32(13.5),
                y: Pt::from_f32(45.0),
                glyph_ids: vec![glyph_id],
                advances: vec![(advance, Pt::ZERO)],
                offsets: vec![(Pt::ZERO, Pt::ZERO)],
                stroke_width: Pt::from_milli_i64(656),
            },
            Command::SetTextRenderingMode(3),
            Command::DrawString {
                x: Pt::from_f32(13.5),
                y: Pt::from_f32(45.0),
                text: "A".to_string(),
            },
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfUa1;
        options.document_lang = Some("en-US".to_string());
        options.document_title = Some("Synthetic bold Unicode".to_string());

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, Some(&registry), &options)
                .expect("render PDF/UA synthetic bold text");
        let pdf = String::from_utf8_lossy(&bytes);
        let content = page_content_bytes(&bytes);
        assert!(!pdf.contains("/Subtype /Type3"));
        assert!(pdf.contains("/Subtype /Form"));
        assert!(pdf.contains("/ToUnicode"));
        assert!(pdf.contains("<0041>"));
        assert_eq!(
            count_token(&content, b" Tj") + count_token(&content, b" TJ"),
            1
        );
        assert_eq!(count_token(&content, b"/P <</MCID 0>> BDC"), 1);
        assert_eq!(count_token(&content, b"/GlyphPaint1 Do"), 1);
    }

    #[test]
    fn tagged_pdf_marks_only_orphan_nontext_paint_as_artifact() {
        let doc = one_page_document(vec![
            Command::DrawRect {
                x: Pt::from_f32(1.0),
                y: Pt::from_f32(2.0),
                width: Pt::from_f32(3.0),
                height: Pt::from_f32(4.0),
            },
            Command::BeginTag {
                role: "Figure".to_string(),
                mcid: Some(0),
                alt: Some("Meaningful rectangle".to_string()),
                scope: None,
                table_id: None,
                col_index: None,
                group_only: false,
                column_span: None,
                row_span: None,
                table_semantics: None,
            },
            Command::DrawRect {
                x: Pt::from_f32(5.0),
                y: Pt::from_f32(6.0),
                width: Pt::from_f32(7.0),
                height: Pt::from_f32(8.0),
            },
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::Tagged;

        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render tagged paint");
        let content = page_content_bytes(&bytes);
        assert_eq!(count_token(&content, b"/Artifact BMC"), 1);
        assert_eq!(count_token(&content, b"/Figure <</MCID 0>> BDC"), 1);
        let content = String::from_utf8_lossy(&content);
        assert!(content.find("/Artifact BMC").unwrap() < content.find(" re\nf\n").unwrap());
        assert!(content.find("EMC\n/Figure").is_some());
    }

    #[test]
    fn tagged_manual_figure_group_keeps_author_supplied_structure() {
        let tag = |group_only, mcid, alt: Option<&str>| Command::BeginTag {
            role: "Figure".to_owned(),
            mcid,
            alt: alt.map(str::to_owned),
            scope: None,
            table_id: None,
            col_index: None,
            group_only,
            column_span: None,
            row_span: None,
            table_semantics: None,
        };
        let doc = one_page_document(vec![
            tag(true, None, None),
            tag(false, Some(0), Some("Component description")),
            Command::EndTag,
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::Tagged;
        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render manually tagged figures");
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("/S /Figure ").count(), 2);
        assert!(!text.contains("/S /Sect "));
        assert!(!text.contains("/S /Span "));
    }

    #[test]
    fn tagged_group_decorations_are_artifacts_without_hiding_nested_figure_paint() {
        let tag = |role: &str, mcid, group_only| Command::BeginTag {
            role: role.to_string(),
            mcid,
            alt: (role == "Figure").then(|| "Meaningful rectangle".to_string()),
            scope: None,
            table_id: None,
            col_index: None,
            group_only,
            column_span: None,
            row_span: None,
            table_semantics: None,
        };
        let rectangle = Command::DrawRect {
            x: Pt::from_f32(1.0),
            y: Pt::from_f32(2.0),
            width: Pt::from_f32(3.0),
            height: Pt::from_f32(4.0),
        };
        let doc = one_page_document(vec![
            tag("P", None, true),
            rectangle.clone(),
            Command::BeginTagActualText {
                role: "Span".to_string(),
                mcid: 0,
                actual_text: "Readable content".to_string(),
            },
            Command::EndTag,
            rectangle.clone(),
            Command::EndTag,
            tag("Figure", Some(1), false),
            tag("Span", None, true),
            rectangle,
            Command::EndTag,
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::Tagged;
        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render grouping-tag decoration");
        let content = String::from_utf8(page_content_bytes(&bytes)).unwrap();
        assert_eq!(content.matches("/Artifact BMC").count(), 2);
        assert!(content.contains("/P BMC\n/Artifact BMC\n"));
        assert!(content.contains("EMC\n/Span <</MCID 0 /ActualText (Readable content)>> BDC"));
        let figure = content.split("/Figure <</MCID 1>> BDC").nth(1).unwrap();
        assert!(
            !figure.contains("/Artifact"),
            "A grouping child must retain its ancestor's MCID coverage"
        );
        assert!(figure.contains(" re\nf\n"));
    }

    #[test]
    fn actual_text_starts_outside_automatic_decoration_artifacts() {
        let doc = one_page_document(vec![
            Command::DrawRect {
                x: Pt::from_f32(1.0),
                y: Pt::from_f32(2.0),
                width: Pt::from_f32(3.0),
                height: Pt::from_f32(4.0),
            },
            Command::BeginTagActualText {
                role: "Span".to_string(),
                mcid: 0,
                actual_text: "Nonvisual content".to_string(),
            },
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::Tagged;
        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render ActualText after decoration");
        let content = String::from_utf8(page_content_bytes(&bytes)).unwrap();
        assert!(content.contains("EMC\n/Span <</MCID 0 /ActualText (Nonvisual content)>> BDC"));
    }

    #[test]
    fn tagged_pdf_emits_screen_reader_only_actual_text_without_glyph_paint() {
        let doc = one_page_document(vec![
            Command::BeginTagActualText {
                role: "Span".to_string(),
                mcid: 0,
                actual_text: "Additional account context".to_string(),
            },
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::Tagged;

        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render tagged screen-reader-only text");
        let content = page_content_bytes(&bytes);
        let content = String::from_utf8_lossy(&content);
        assert!(content.contains("/Span <</MCID 0 /ActualText (Additional account context)>> BDC"));
        assert!(!content.contains(" Tj"));
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/S /Span"));
        assert!(pdf.contains("/ActualText (Additional account context)"));

        let unicode_doc = one_page_document(vec![
            Command::BeginTagActualText {
                role: "Span".to_string(),
                mcid: 0,
                actual_text: "Résumé – 東京".to_string(),
            },
            Command::EndTag,
        ]);
        let unicode_bytes =
            document_to_pdf_with_metrics_and_registry(&unicode_doc, None, None, &options)
                .expect("render Unicode screen-reader-only text");
        let unicode_pdf = String::from_utf8_lossy(&unicode_bytes);
        assert!(
            unicode_pdf.contains("/ActualText <FEFF005200E900730075006D00E900202013002067714EAC>")
        );
    }

    #[test]
    fn synthetic_bold_form_preserves_sharp_miter_tips() {
        use GlyphOutlineCommand::{Close, LineTo, MoveTo};

        // At the apex the stroke extends sqrt(10) radii above the outline.
        // A Form clips everything outside its BBox, even with no page clip.
        let triangle = RegisteredGlyphOutline {
            units_per_em: 1000,
            advance: 800,
            commands: vec![
                MoveTo(100.0, 0.0),
                LineTo(400.0, 900.0),
                LineTo(700.0, 0.0),
                Close,
            ],
        };
        let (_, plain, advance) = glyph_outline_program(&triangle, 0);
        assert_eq!(plain, [100.0, -900.0, 700.0, 0.0]);
        let (paint, clip, bold_advance) = glyph_outline_program(&triangle, 30_000);
        assert!(paint.contains("0 j\n4 M\n30 w\n"));
        assert_eq!(advance, bold_advance);
        assert_eq!(clip, [40.0, -960.0, 760.0, 60.0]);
        let bold = glyph_ink_bounds(&triangle, 30_000);
        let tip = -900.0 - 15.0 * 10.0_f32.sqrt();
        assert!((bold[1] - tip).abs() < 0.001, "unexpected apex {bold:?}");
        assert_eq!(bold[3], 15.0);

        // The apex can be the join closed by h, in either winding direction.
        let mut reversed = triangle.clone();
        reversed.commands = vec![
            MoveTo(400.0, 900.0),
            LineTo(100.0, 0.0),
            LineTo(700.0, 0.0),
            Close,
        ];
        assert_eq!(glyph_ink_bounds(&reversed, 30_000), bold);

        // Both tangents differ from the chords. Degenerate controls at
        // the vertex must not hide the join or turn it into a bevel.
        let mut curved = triangle.clone();
        curved.commands = vec![
            MoveTo(0.0, 0.0),
            GlyphOutlineCommand::QuadTo(300.0, 600.0, 400.0, 900.0),
            GlyphOutlineCommand::CurveTo(400.0, 900.0, 500.0, 600.0, 800.0, 0.0),
            Close,
        ];
        assert!((glyph_ink_bounds(&curved, 30_000)[1] - tip).abs() < 0.001);
    }

    #[test]
    fn synthetic_bold_margin_bounds_do_not_pad_every_edge_by_the_miter_limit() {
        use GlyphOutlineCommand::{Close, CurveTo, LineTo, MoveTo, QuadTo};

        // The managed page-margin paint check needs just one radius
        // on all four sides of a rectangular stroke.
        let mut glyph = RegisteredGlyphOutline {
            units_per_em: 1000,
            advance: 800,
            commands: vec![
                MoveTo(60.0, 0.0),
                LineTo(60.0, 800.0),
                LineTo(700.0, 800.0),
                LineTo(700.0, 0.0),
                Close,
            ],
        };
        let expected = [45.0, -815.0, 715.0, 15.0];
        assert_eq!(glyph_ink_bounds(&glyph, 30_000), expected);
        // Two curves meet at an apex too sharp for a four-radius miter.
        // Repeated control points and an explicit closing line are legal.
        glyph.commands = vec![
            MoveTo(60.0, 0.0),
            QuadTo(360.0, 800.0, 360.0, 800.0),
            CurveTo(360.0, 800.0, 370.0, 700.0, 700.0, 0.0),
            LineTo(60.0, 0.0),
            Close,
        ];
        assert_eq!(glyph_ink_bounds(&glyph, 30_000)[1], expected[1]);
    }

    #[test]
    fn synthetic_bold_glyph_run_reuses_one_stroked_paint_form() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");
        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let glyph_id = registry.map_glyph_id_for_char(&inter_name, 'A');
        assert_ne!(glyph_id, 0);
        let advance = Pt::from_f32(21.0).mul_ratio(
            i32::from(registry.glyph_advance(&inter_name, glyph_id)),
            1000,
        );
        let outline = registry
            .glyph_outline_for_id(&inter_name, glyph_id)
            .expect("outline for A");
        let (_, [left, top, right, bottom], _) = glyph_outline_program(&outline, 0);
        let doc = one_page_document(vec![
            Command::SetFontName(inter_name),
            Command::SetFontSize(Pt::from_f32(21.0)),
            Command::DrawSyntheticBoldGlyphRun {
                x: Pt::from_f32(13.5),
                y: Pt::from_f32(45.0),
                glyph_ids: vec![glyph_id, glyph_id, glyph_id],
                advances: vec![(advance, Pt::ZERO); 3],
                offsets: vec![(Pt::ZERO, Pt::ZERO); 3],
                stroke_width: Pt::from_milli_i64(656),
            },
        ]);

        let bytes = document_to_pdf_with_metrics_and_registry(
            &doc,
            None,
            Some(&registry),
            &PdfOptions::default(),
        )
        .expect("render reusable synthetic-bold glyph run");
        let pdf = String::from_utf8_lossy(&bytes);
        let content = page_content_bytes(&bytes);
        assert!(!pdf.contains("/Subtype /Type3"));
        assert_eq!(count_token(&bytes, b"/Subtype /Form"), 1);
        let parsed = LoDocument::load_mem(&bytes).expect("parse PDF");
        let form = parsed
            .objects
            .values()
            .filter_map(|object| object.as_stream().ok())
            .find(|stream| {
                matches!(
                    stream.dict.get(b"Subtype"),
                    Ok(LoObject::Name(name)) if name.as_slice() == b"Form"
                )
            })
            .expect("glyph paint form");
        assert_eq!(
            form.filters().expect("form filters"),
            vec![b"FlateDecode".as_slice()]
        );
        let program = form.get_plain_content().expect("inflate glyph form");
        let paint = std::str::from_utf8(&program).expect("glyph commands");
        assert!(paint.contains("31.238 w"));
        // A reusable clip must leave room for the full miter limit even
        // when a PDF reader rasterizes a transformed instance of the Form.
        let pad = 4.0 * (31.238 / 2.0);
        let clip = format!(
            "/Subtype /Form /BBox [{} {} {} {}]",
            fmt(left - pad),
            fmt(top - pad),
            fmt(right + pad),
            fmt(bottom + pad)
        );
        assert!(pdf.contains(&clip), "missing glyph clip {clip}");
        assert!(paint.contains("B\n"));
        assert_eq!(count_token(&content, b" Tj"), 0);
        assert_eq!(count_token(&content, b"/GlyphPaint1 Do"), 3);
    }

    #[test]
    fn document_metadata_title_uses_pdf_text_encoding_without_changing_ascii() {
        assert_eq!(
            info_object(Some("Account (A)\\B"), PdfProfile::None, None),
            r"<< /Title (Account \(A\)\\B) >>"
        );
        for profile in [PdfProfile::None, PdfProfile::Tagged, PdfProfile::PdfUa1] {
            assert!(
                info_object(Some("Crédit & résumé"), profile, None).contains(
                    "/Title <FEFF0043007200E9006400690074002000260020007200E900730075006D00E9>"
                )
            );
            assert!(
                info_object(Some("東京 🧾"), profile, None)
                    .contains("/Title <FEFF67714EAC0020D83EDDFE>")
            );
        }
    }

    #[test]
    fn document_metadata_unicode_title_matches_info_and_xmp_in_rendered_pdf() {
        let doc = one_page_document(vec![]);
        let options = PdfOptions {
            pdf_profile: PdfProfile::Tagged,
            document_lang: Some("fr-CA".to_string()),
            document_title: Some("Crédit & résumé".to_string()),
            ..PdfOptions::default()
        };
        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("render Unicode metadata");
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(
            pdf.contains(
                "/Title <FEFF0043007200E9006400690074002000260020007200E900730075006D00E9>"
            )
        );
        assert!(pdf.contains("/Lang (fr-CA)"));
        assert!(pdf.contains("Crédit &amp; résumé</rdf:li>"));
        assert!(!pdf.contains("/Title (Crédit"));
    }

    #[test]
    fn pdfua1_emits_pdfua_xmp_and_tagged_structure() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");
        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let doc = one_page_document(vec![
            Command::BeginTag {
                role: "P".to_string(),
                mcid: Some(0),
                alt: None,
                scope: None,
                table_id: None,
                col_index: None,
                group_only: false,
                column_span: None,
                row_span: None,
                table_semantics: None,
            },
            Command::SetFontName(inter_name),
            Command::SetFontSize(Pt::from_f32(12.0)),
            Command::DrawString {
                x: Pt::from_f32(72.0),
                y: Pt::from_f32(88.0),
                text: "Tagged PDF/UA seed".to_string(),
            },
            Command::EndTag,
        ]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfUa1;
        options.document_lang = Some("en-US".to_string());
        options.document_title = Some("PDF/UA seed".to_string());

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, Some(&registry), &options)
                .expect("pdf/ua seed bytes");
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("pdfuaid:part=\"1\""));
        assert!(pdf.contains("/Type /Metadata /Subtype /XML"));
        assert!(
            pdf.contains("<dc:language><rdf:Bag><rdf:li>en-US</rdf:li></rdf:Bag></dc:language>")
        );
        assert!(pdf.contains("/StructTreeRoot"));
        assert!(pdf.contains("/MarkInfo << /Marked true >>"));
        assert!(pdf.contains("/Lang (en-US)"));
        assert!(pdf.contains("/FontFile2"));
    }

    #[test]
    fn pdfua1_requires_embedded_fonts_for_text() {
        let doc = text_page("Helvetica", "PDF/UA-1 requires embedded text fonts");
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfUa1;
        options.document_lang = Some("en-US".to_string());
        options.document_title = Some("PDF/UA seed".to_string());

        let err = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect_err("pdf/ua-1 text should fail without an embedded font registry");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("pdfua1 requires a font registry"));
    }

    #[test]
    fn pdfua1_does_not_require_an_unused_restored_font() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let mut registry = FontRegistry::new();
        let name = registry
            .register_bytes(std::fs::read(&inter_path).unwrap(), None)
            .expect("register font");
        let mut doc = text_page(&name, "Embedded text");
        // A transformed element restores the canvas's default font after its
        // last text run. Selection alone must not embed or validate that font.
        doc.pages[0]
            .commands
            .push(Command::SetFontName("Helvetica".to_string()));
        let options = PdfOptions {
            pdf_profile: PdfProfile::PdfUa1,
            document_lang: Some("en-US".to_string()),
            document_title: Some("Unused font selection".to_string()),
            ..PdfOptions::default()
        };
        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, Some(&registry), &options)
                .expect("only painted text requires an embedded font");
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/FontFile2"));
        assert!(!pdf.contains("/BaseFont /Helvetica"));
    }

    #[test]
    fn wtpdf_profiles_emit_pdf_declarations_and_pdf20_structure() {
        let doc = one_page_document(vec![]);
        for (profile, declaration) in [
            (
                PdfProfile::Wtpdf1r,
                "http://pdfa.org/declarations/wtpdf#reuse1.0",
            ),
            (
                PdfProfile::Wtpdf1a,
                "http://pdfa.org/declarations/wtpdf#accessibility1.0",
            ),
        ] {
            let mut options = PdfOptions::default();
            options.pdf_profile = profile;
            options.document_lang = Some("en-US".to_string());
            options.document_title = Some("WTPDF seed".to_string());

            let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
                .expect("wtpdf seed bytes");
            let pdf = String::from_utf8_lossy(&bytes);
            assert!(pdf.starts_with("%PDF-2.0"));
            assert!(pdf.contains("<pdfd:declarations>"));
            assert!(pdf.contains(declaration));
            assert!(pdf.contains("/StructTreeRoot"));
            assert!(pdf.contains("/MarkInfo << /Marked true >>"));
            assert!(pdf.contains("/S /Document"));
            assert!(pdf.contains("/NS (http://iso.org/pdf2/ssn)"));
            assert!(pdf.contains("/Lang (en-US)"));
        }
    }

    #[test]
    fn pdfvt1_emits_pdfx_and_pdfvt_metadata_deterministically() {
        let doc = one_page_document(vec![]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfVt1;
        options.document_title = Some("Print specimen".into());
        options.document_timestamp = Some("2026-09-30T00:00:00Z".parse().unwrap());
        options.output_intent = Some(OutputIntent::new(
            crate::icc::tests::structural_fixture(),
            3,
            "sRGB IEC61966-2.1",
            Some("sRGB".to_string()),
        ));

        let first = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options).unwrap();
        let second = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options).unwrap();
        assert_eq!(first, second);

        let pdf = String::from_utf8_lossy(&first);
        assert!(pdf.contains("<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>"));
        assert!(pdf.contains("pdfvtid:GTS_PDFVTVersion=\"PDF/VT-1\""));
        assert!(pdf.contains("pdfvtid:GTS_PDFVTModDate=\"2026-09-30T00:00:00Z\""));
        assert!(pdf.contains("xmp:ModifyDate=\"2026-09-30T00:00:00Z\""));
        assert!(pdf.contains("/Type /Metadata /Subtype /XML"));
        assert!(pdf.contains("/S /GTS_PDFX"));
        assert!(pdf.contains("/GTS_PDFVTVersion (PDF/VT-1)"));
        assert!(pdf.contains("/DPartRoot"));
        assert!(pdf.contains("/DPartRootNode"));
        assert!(pdf.contains("/NodeNameList [/Job /Record /Document]"));
        assert!(pdf.contains("/RecordLevel 1"));
        assert!(pdf.contains("/Type /DPart"));
        assert!(pdf.contains("/DPart "));
        assert!(pdf.contains("/ID [<"));
    }

    #[test]
    fn profile_debug_log_reports_deterministic_profile_state() {
        let doc = one_page_document(vec![]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfVt1;
        options.document_title = Some("Print specimen".into());
        options.document_timestamp = Some("2026-09-30T00:00:00Z".parse().unwrap());
        options.output_intent = Some(OutputIntent::new(
            crate::icc::tests::structural_fixture(),
            3,
            "sRGB IEC61966-2.1",
            Some("sRGB".to_string()),
        ));
        let path = temp_log_path("pdf_profile_debug");
        let debug = Arc::new(crate::debug::DebugLogger::new(&path).expect("debug logger"));

        let _ = document_to_pdf_with_metrics_and_registry_with_logs(
            &doc,
            None,
            None,
            &options,
            Some(debug.clone()),
            None,
        )
        .expect("pdf bytes");
        debug.flush();
        drop(debug);

        let log = std::fs::read_to_string(&path).expect("read debug log");
        assert!(log.contains("\"type\":\"jit.pdf_profile\""));
        assert!(log.contains("\"pdf_profile\":\"pdfvt1\""));
        assert!(log.contains("\"metadata\":true"));
        assert!(log.contains("\"output_intent\":true"));
        assert!(log.contains("\"pdfvt_dpart_root\":true"));
        assert!(log.contains("\"requires_embedded_fonts\":true"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn ocg_and_artifact_marked_content_emit_tokens() {
        let doc = one_page_document(vec![
            Command::BeginOptionalContent {
                name: "WM".to_string(),
            },
            Command::BeginArtifact {
                subtype: Some("Watermark".to_string()),
            },
            Command::DrawRect {
                x: Pt::from_f32(12.0),
                y: Pt::from_f32(16.0),
                width: Pt::from_f32(40.0),
                height: Pt::from_f32(20.0),
            },
            Command::EndMarkedContent,
            Command::EndMarkedContent,
        ]);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/OCProperties"));
        assert!(pdf.contains("/Type /OCG"));
        assert!(pdf.contains("/Properties << /WM"));
        assert!(count_page_content_token(&bytes, b"/Artifact <</Subtype /Watermark>> BDC") > 0);
        assert!(count_page_content_token(&bytes, b"/OC /WM BDC") > 0);
    }

    #[test]
    fn image_xobject_reused_across_pages_for_same_source() {
        let image_source = "examples/img/full_bleed-logo_small.png".to_string();
        let image_cmd = |resource_id: String| Command::DrawImage {
            x: Pt::from_f32(12.0),
            y: Pt::from_f32(16.0),
            width: Pt::from_f32(60.0),
            height: Pt::from_f32(30.0),
            resource_id,
            interpolate: true,
            source_clip: None,
        };

        let doc_one = Document {
            page_size: Size::a4(),
            pages: vec![Page {
                commands: vec![image_cmd(image_source.clone())],
            }],
        };
        let doc_multi = Document {
            page_size: Size::a4(),
            pages: vec![
                Page {
                    commands: vec![image_cmd(image_source.clone())],
                },
                Page {
                    commands: vec![image_cmd(image_source)],
                },
            ],
        };

        let pdf_one =
            document_to_pdf_with_metrics_and_registry(&doc_one, None, None, &PdfOptions::default())
                .unwrap();
        let pdf_multi = document_to_pdf_with_metrics_and_registry(
            &doc_multi,
            None,
            None,
            &PdfOptions::default(),
        )
        .unwrap();

        // The same image source should embed once and be drawn on every page.
        let image_objs_one = count_token(&pdf_one, b"/Subtype /Image");
        let image_objs_multi = count_token(&pdf_multi, b"/Subtype /Image");
        let draws_one = count_page_content_token(&pdf_one, b"/Im1 Do");
        let draws_multi = count_page_content_token(&pdf_multi, b"/Im1 Do");

        assert!(image_objs_one > 0);
        assert_eq!(image_objs_one, image_objs_multi);
        assert_eq!(draws_one, 1);
        assert_eq!(draws_multi, 2);
    }

    #[test]
    fn form_xobject_emitted_in_writer_path() {
        let form_id = "wm-form".to_string();
        let doc = one_page_document(vec![
            Command::DefineForm {
                resource_id: form_id.clone(),
                width: Pt::from_f32(64.0),
                height: Pt::from_f32(24.0),
                commands: vec![
                    Command::SetFillColor(Color {
                        r: 1.0,
                        g: 0.0,
                        b: 0.0,
                    }),
                    Command::DrawRect {
                        x: Pt::from_f32(0.0),
                        y: Pt::from_f32(0.0),
                        width: Pt::from_f32(64.0),
                        height: Pt::from_f32(24.0),
                    },
                ],
            },
            Command::DrawForm {
                x: Pt::from_f32(72.0),
                y: Pt::from_f32(88.0),
                width: Pt::from_f32(64.0),
                height: Pt::from_f32(24.0),
                resource_id: form_id,
            },
        ]);

        let mut bytes = Vec::new();
        let written = document_to_pdf_with_metrics_and_registry_to_writer(
            &doc,
            None,
            None,
            &PdfOptions::default(),
            &mut bytes,
        )
        .unwrap();
        assert_eq!(written, bytes.len());

        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/Subtype /Form"));
        assert!(pdf.contains("/XObject"));
        assert!(count_page_content_token(&bytes, b"/Fm1 Do") > 0);
    }

    #[test]
    fn form_xobject_emitted_in_buffer_path() {
        let form_id = "wm-form".to_string();
        let doc = one_page_document(vec![
            Command::DefineForm {
                resource_id: form_id.clone(),
                width: Pt::from_f32(50.0),
                height: Pt::from_f32(20.0),
                commands: vec![Command::DrawRect {
                    x: Pt::from_f32(0.0),
                    y: Pt::from_f32(0.0),
                    width: Pt::from_f32(50.0),
                    height: Pt::from_f32(20.0),
                }],
            },
            Command::DrawForm {
                x: Pt::from_f32(40.0),
                y: Pt::from_f32(40.0),
                width: Pt::from_f32(50.0),
                height: Pt::from_f32(20.0),
                resource_id: form_id,
            },
        ]);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/Subtype /Form"));
        assert!(count_page_content_token(&bytes, b"/Fm1 Do") > 0);
    }

    #[test]
    fn isolated_form_xobject_emits_transparency_group() {
        let form_id = "isolated-form".to_string();
        let doc = one_page_document(vec![
            Command::DefineIsolatedForm {
                resource_id: form_id.clone(),
                width: Pt::from_f32(50.0),
                height: Pt::from_f32(20.0),
                commands: vec![Command::DrawRect {
                    x: Pt::from_f32(0.0),
                    y: Pt::from_f32(0.0),
                    width: Pt::from_f32(50.0),
                    height: Pt::from_f32(20.0),
                }],
            },
            Command::DrawForm {
                x: Pt::from_f32(40.0),
                y: Pt::from_f32(40.0),
                width: Pt::from_f32(50.0),
                height: Pt::from_f32(20.0),
                resource_id: form_id,
            },
        ]);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/Subtype /Form"));
        assert!(pdf.contains("/Group << /S /Transparency /I true /K false >>"));
    }

    #[test]
    fn large_page_content_stream_is_flate_compressed_by_default() {
        let mut commands = Vec::new();
        commands.push(Command::SetFontName("Helvetica".to_string()));
        commands.push(Command::SetFontSize(Pt::from_f32(10.0)));
        for i in 0..240 {
            commands.push(Command::DrawString {
                x: Pt::from_f32(36.0),
                y: Pt::from_f32(36.0 + (i as f32)),
                text: format!("compression_probe_line_{}", i),
            });
        }
        let doc = one_page_document(commands);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .expect("pdf bytes");
        let filter = first_page_content_filter(&bytes).expect("filter present");
        assert_eq!(filter.as_slice(), b"FlateDecode");
    }

    #[test]
    fn content_stream_compression_can_be_threshold_disabled() {
        let doc = one_page_document(vec![Command::DrawRect {
            x: Pt::from_f32(1.0),
            y: Pt::from_f32(2.0),
            width: Pt::from_f32(3.0),
            height: Pt::from_f32(4.0),
        }]);
        let mut options = PdfOptions::default();
        options.compress_content_stream_min_bytes = usize::MAX;

        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("pdf bytes");
        assert!(first_page_content_filter(&bytes).is_none());
    }

    #[test]
    fn jpeg_embedding_keeps_bytes_and_validates_entropy_unless_explicitly_trusted() {
        let jpeg = crate::jpeg_native::gray_test_jpeg();
        let default = PdfOptions::default();
        let trusted = PdfOptions {
            trusted_jpeg_passthrough: true,
            ..Default::default()
        };
        let html = format!(
            "<img src=\"data:image/jpeg;base64,{}\">",
            crate::base64::encode_standard(&jpeg)
        );
        let render = |enabled| {
            crate::FullBleed::builder()
                .trusted_jpeg_passthrough(enabled)
                .build()
                .unwrap()
                .render_to_buffer(&html, "img { width: 48pt; height: 48pt; }")
                .unwrap()
        };
        let pdf = render(false);
        assert_eq!(pdf, render(true));
        assert_eq!(count_token(&pdf, b"/DCTDecode"), 1);
        assert_eq!(count_token(&pdf, b"/ColorSpace /DeviceGray"), 1);
        assert_eq!(count_token(&pdf, &jpeg), 1);
        let mut corrupt = jpeg;
        let entropy = corrupt.len() - 3;
        corrupt[entropy] = 0x80; // The DC code starts with an undefined one bit.
        assert!(decode_image_bytes(corrupt.clone(), None, &default).is_none());
        assert!(decode_image_bytes(corrupt.clone(), None, &trusted).is_some());
        // Even trusted input must not bypass pixel decoding in a source crop.
        assert!(
            decode_image_bytes_variant(
                &corrupt,
                None,
                ImageSourceClip {
                    left: Pt::ZERO,
                    top: Pt::ZERO,
                    right: Pt::from_f32(4.0),
                    bottom: Pt::from_f32(8.0),
                    snap_target_origin_to_css_pixel: false,
                },
                Pt::from_f32(8.0),
                Pt::from_f32(8.0)
            )
            .is_none()
        );
        corrupt.pop();
        assert!(decode_image_bytes(corrupt, Some("image/jpeg"), &trusted).is_none());
    }

    #[test]
    fn png_stream_roundtrips_split_idat_and_all_rgb_pixels_through_pdf() {
        // Four distinct pixels, two IDATs, and Sub and Up row predictors.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAABUlEQVR4nGP8z4v7qDIAAAARSURBVMDA+J+BiZHh/3+G/wAeHAUBDGZOCQAAAABJRU5ErkJggg==";
        let expected = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let compressed =
            crate::base64::decode_standard("eJxj/M/AwPifgYmR4f9/hv8AHhwFAQ==").unwrap();
        let html = format!("<img src=\"data:image/png;base64,{png}\">");
        for enabled in [false, true] {
            let pdf = crate::FullBleed::builder()
                .reuse_png_streams(enabled)
                .build()
                .unwrap()
                .render_to_buffer(&html, "img { width: 48pt; height: 48pt; }")
                .unwrap();
            let parsed = LoDocument::load_mem(&pdf).unwrap();
            let stream = parsed
                .objects
                .values()
                .filter_map(|obj| obj.as_stream().ok())
                .find(|stream| {
                    matches!(
                        stream.dict.get(b"Subtype"),
                        Ok(LoObject::Name(name)) if name.as_slice() == b"Image"
                    )
                })
                .expect("embedded PNG image");
            assert_eq!(stream.dict.get(b"DecodeParms").is_ok(), enabled);
            assert_eq!(stream.get_plain_content().unwrap(), expected);
            if enabled {
                assert_eq!(stream.content, compressed);
            }
        }
    }

    #[test]
    fn png_stream_roundtrips_packed_gray_and_indexed_with_soft_mask() {
        // 3 x 2, two IDATs, nonzero padding, Sub/Up and a short tRNS table.
        let gray = "iVBORw0KGgoAAAANSUhEUgAAAAMAAAACBAAAAAB979THAAAAA0lEQVR4nGOqZ4K+AAAAC0lEQVQUUmIymAAAAeQA+AOMfzAAAAAASUVORK5CYII=";
        let indexed = "iVBORw0KGgoAAAANSUhEUgAAAAMAAAACAgMAAADgGo6JAAAACVBMVEX/gAAICAgAgP+WAfbUAAAAAnRSTlMAgJsrThgAAAADSURBVHicY6pngr4AAAAJSURBVJBmqgAAANEAlgvdvwcAAAAASUVORK5CYII=";
        let html = format!(
            r#"<img src="data:image/png;base64,{gray}"><img src="data:image/png;base64,{indexed}">"#
        );
        let render = |enabled| {
            crate::FullBleed::builder()
                .reuse_png_streams(enabled)
                .build()
                .unwrap()
                .render_to_buffer(
                    &html,
                    "@page { size: 144pt 80pt; margin: 0; } img { width: 48pt; height: 32pt; }",
                )
                .unwrap()
        };
        let preview = |bytes: &[u8]| {
            crate::pdf_raster::pdf_bytes_to_png_pages(bytes, 72, None, false).unwrap()
        };
        let pdf = render(true);
        assert_eq!(preview(&pdf), preview(&render(false)));
        let parsed = LoDocument::load_mem(&pdf).unwrap();
        let mut depths = Vec::new();
        for image in parsed.objects.values().filter_map(|v| v.as_stream().ok()) {
            let Ok(params) = image.dict.get(b"DecodeParms") else {
                continue;
            };
            let params = params.as_dict().unwrap();
            let depth = image
                .dict
                .get(b"BitsPerComponent")
                .unwrap()
                .as_i64()
                .unwrap();
            depths.push(depth);
            for (key, value) in [
                ("Predictor", 15),
                ("Columns", 3),
                ("Colors", 1),
                ("BitsPerComponent", depth),
            ] {
                assert_eq!(params.get(key.as_bytes()).unwrap().as_i64().unwrap(), value);
            }
            let color = image.dict.get(b"ColorSpace").unwrap();
            let compressed = if depth == 4 {
                assert_eq!(color.as_name().unwrap(), b"DeviceGray");
                assert!(image.dict.get(b"SMask").is_err());
                assert_eq!(image.get_plain_content().unwrap(), [0x12, 0x34, 0x42, 0xc4]);
                "eJxjFFJiMpgAAAHkAPg="
            } else {
                let space = color.as_array().unwrap();
                assert_eq!(space[0].as_name().unwrap(), b"Indexed");
                assert_eq!(space[1].as_name().unwrap(), b"DeviceRGB");
                assert_eq!(space[2].as_i64().unwrap(), 2);
                assert_eq!(
                    space[3].as_str().unwrap(),
                    [255, 128, 0, 8, 8, 8, 0, 128, 255]
                );
                assert_eq!(image.get_plain_content().unwrap(), [0x1b, 0x93]);
                let key = image.dict.get(b"SMask").unwrap().as_reference().unwrap();
                let mask = parsed.objects[&key].as_stream().unwrap();
                assert_eq!(
                    mask.get_plain_content().unwrap(),
                    [0, 128, 255, 255, 128, 0]
                );
                "eJxjkGaqAAAA0QCW"
            };
            assert_eq!(
                image.content,
                crate::base64::decode_standard(compressed).unwrap()
            );
        }
        depths.sort_unstable();
        assert_eq!(depths, [2, 4]);
    }

    #[test]
    fn source_clipped_image_embeds_only_enclosing_source_pixels() {
        let mut source = crate::image_native::RgbaImage::new(8, 4);
        for y in 0..4 {
            for x in 0..8 {
                source.put_pixel(
                    x,
                    y,
                    crate::image_native::Rgba(if x < 4 {
                        [255, 0, 0, 255]
                    } else {
                        [0, 255, 0, 255]
                    }),
                );
            }
        }
        let png = crate::image_native::encode_png_rgba8(source.as_bytes(), 8, 4)
            .expect("encode source image");
        let data_uri = format!(
            "data:image/png;base64,{}",
            crate::base64::encode_standard(png)
        );
        let doc = one_page_document(vec![Command::DrawImage {
            x: Pt::from_f32(400.2),
            y: Pt::from_f32(20.0),
            width: Pt::from_f32(48.0),
            height: Pt::from_f32(24.0),
            resource_id: data_uri,
            interpolate: true,
            source_clip: Some(ImageSourceClip {
                left: Pt::from_f32(9.8),
                top: Pt::ZERO,
                right: Pt::from_f32(43.8),
                bottom: Pt::from_f32(24.0),
                snap_target_origin_to_css_pixel: false,
            }),
        }]);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .expect("pdf bytes");
        assert!(
            bytes
                .windows(b"/Width 7 /Height 4".len())
                .any(|window| window == b"/Width 7 /Height 4"),
            "expected the hidden first source column to be omitted"
        );
        assert!(
            !bytes
                .windows(b"/Width 8 /Height 4".len())
                .any(|window| window == b"/Width 8 /Height 4")
        );
    }

    #[test]
    fn image_streams_emit_binary_filters_without_asciihex() {
        let image_source = "examples/img/full_bleed-logo_small.png".to_string();
        let doc = one_page_document(vec![Command::DrawImage {
            x: Pt::from_f32(12.0),
            y: Pt::from_f32(16.0),
            width: Pt::from_f32(60.0),
            height: Pt::from_f32(30.0),
            resource_id: image_source,
            interpolate: true,
            source_clip: None,
        }]);

        let bytes =
            document_to_pdf_with_metrics_and_registry(&doc, None, None, &PdfOptions::default())
                .expect("pdf bytes");
        assert!(count_token(&bytes, b"/Subtype /Image") > 0);
        assert!(count_token(&bytes, b"/Filter /FlateDecode") > 0);
        assert_eq!(count_token(&bytes, b"/ASCIIHexDecode"), 0);
    }

    #[test]
    fn embedded_font_streams_emit_without_asciihex() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");

        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let doc = text_page(&inter_name, "Font binary stream check");

        let bytes = document_to_pdf_with_metrics_and_registry(
            &doc,
            None,
            Some(&registry),
            &PdfOptions::default(),
        )
        .expect("pdf bytes");
        assert_eq!(count_token(&bytes, b"/FontFile2"), 1);
        assert_eq!(count_token(&bytes, b"/ASCIIHexDecode"), 0);
    }

    const BARS: &[u8] = include_bytes!("../tests/fixtures/color-glyph/FullbleedBars-Regular.ttf");

    #[test]
    fn color_glyphs_keep_text_and_reuse_forms_without_poisoning_the_cache() {
        let mut registry = FontRegistry::new();
        let name = registry
            .register_bytes(BARS.to_vec(), Some("FullbleedBars-Regular.ttf"))
            .unwrap();
        let render = |doc: &Document| {
            document_to_pdf_with_metrics_and_registry(
                doc,
                None,
                Some(&registry),
                &PdfOptions::default(),
            )
            .unwrap()
        };
        let bars = text_page(&name, "AAB");
        let bytes = render(&bars);
        assert_eq!(count_token(&bytes, b"/Subtype /Form"), 2);
        assert_eq!(count_token(&bytes, b"/ToUnicode"), 1);
        assert!(count_token(&bytes, b"+FullbleedBars-Regular") > 0);
        // X has an unsupported second paint. No partial form or stripped font.
        for text in ["X", "AX", "C"] {
            let pdf = render(&text_page(&name, text));
            assert_eq!(
                count_token(&pdf, b"/Subtype /Form"),
                usize::from(text == "AX")
            );
            let parsed = LoDocument::load_mem(&pdf).unwrap();
            assert!(parsed.objects.values().any(|object| match object {
                LoObject::Stream(stream) if stream.dict.get(b"Length1").is_ok() =>
                    stream.get_plain_content().is_ok_and(|data| data == BARS),
                _ => false,
            }));
        }
        let hidden = one_page_document(vec![
            Command::SetFontName(name.clone()),
            Command::SetFontSize(Pt::from_f32(12.)),
            Command::SetTextRenderingMode(3),
            Command::DrawString {
                x: Pt::ZERO,
                y: Pt::ZERO,
                text: "A".to_owned(),
            },
        ]);
        assert_eq!(count_token(&render(&hidden), b"/Subtype /Form"), 0);
        assert_eq!(render(&bars), bytes);
    }

    #[test]
    fn static_truetype_fonts_are_subset_named_compressed_and_parseable() {
        let source =
            include_bytes!("../python/fullbleed_assets/fonts/NotoSansMath-Regular.ttf").to_vec();
        let mut registry = FontRegistry::new();
        let name = registry
            .register_bytes(source.clone(), Some("NotoSansMath-Regular.ttf"))
            .expect("register static TrueType");
        let doc = text_page(&name, "Subset ABC xyz 0123");

        let bytes = document_to_pdf_with_metrics_and_registry(
            &doc,
            None,
            Some(&registry),
            &PdfOptions::default(),
        )
        .expect("subset PDF");
        let pdf = String::from_utf8_lossy(&bytes);
        let marker = "+NotoSansMath-Regular";
        let marker_offset = pdf.find(marker).expect("subset base font name");
        let tag = pdf
            .get(marker_offset.saturating_sub(6)..marker_offset)
            .expect("six-character subset tag");
        assert_eq!(tag.len(), 6);
        assert!(tag.bytes().all(|byte| byte.is_ascii_uppercase()));

        let parsed_pdf = LoDocument::load_mem(&bytes).expect("parse PDF");
        let font_stream = parsed_pdf
            .objects
            .values()
            .filter_map(|object| match object {
                LoObject::Stream(stream) if stream.dict.get(b"Length1").is_ok() => Some(stream),
                _ => None,
            })
            .find(|stream| {
                stream
                    .get_plain_content()
                    .is_ok_and(|data| data.starts_with(b"\0\x01\0\0"))
            })
            .expect("embedded TrueType stream");
        assert_eq!(
            font_stream.filters().expect("font filters"),
            vec![b"FlateDecode".as_slice()]
        );
        let program = font_stream
            .get_plain_content()
            .expect("inflate font program");
        assert!(program.len() < source.len() / 2);
        assert!(SfntFace::parse(&program, 0).is_ok());
        assert!(bytes.len() < source.len() / 2);
    }

    #[test]
    fn icc_stream_emits_without_asciihex() {
        let doc = one_page_document(vec![]);
        let mut options = PdfOptions::default();
        options.pdf_profile = PdfProfile::PdfX4;
        options.document_title = Some("Print specimen".into());
        options.document_timestamp = Some("2026-09-30T00:00:00Z".parse().unwrap());
        options.output_intent = Some(OutputIntent::new(
            crate::icc::tests::structural_fixture(),
            3,
            "sRGB IEC61966-2.1",
            Some("sRGB".to_string()),
        ));

        let bytes = document_to_pdf_with_metrics_and_registry(&doc, None, None, &options)
            .expect("pdf bytes");
        assert!(count_token(&bytes, b"/OutputIntents") > 0);
        assert!(count_token(&bytes, b"/DestOutputProfile") > 0);
        assert_eq!(count_token(&bytes, b"/ASCIIHexDecode"), 0);
    }

    #[test]
    fn pdf_link_perf_reports_content_stream_compression_counters() {
        let mut commands = Vec::new();
        commands.push(Command::SetFontName("Helvetica".to_string()));
        commands.push(Command::SetFontSize(Pt::from_f32(10.0)));
        for i in 0..220 {
            commands.push(Command::DrawString {
                x: Pt::from_f32(40.0),
                y: Pt::from_f32(40.0 + i as f32),
                text: format!("perf_counter_probe_line_{}", i),
            });
        }
        let doc = one_page_document(commands);
        let path = temp_log_path("pdf_link_content_stream_perf");
        let perf = Arc::new(crate::perf::PerfLogger::new(&path).expect("perf logger"));

        let mut writer = Vec::new();
        let _ = document_to_pdf_with_metrics_and_registry_to_writer_with_logs(
            &doc,
            None,
            None,
            &PdfOptions::default(),
            &mut writer,
            None,
            Some(perf.clone()),
        )
        .expect("pdf write");
        perf.flush();
        drop(perf);

        let log = std::fs::read_to_string(&path).expect("read perf log");
        assert!(log.contains("\"name\":\"pdf.link\""));
        assert!(log.contains("\"content_stream_raw_bytes\""));
        assert!(log.contains("\"content_stream_encoded_bytes\""));
        assert!(log.contains("\"content_stream_compressed\""));
        assert!(log.contains("\"content_stream_ratio_ppm\""));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn streaming_writer_dedupes_same_embedded_font_across_documents() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");

        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");

        let doc_a = text_page(&inter_name, "Record A");
        let doc_b = text_page(&inter_name, "Record B");

        let mut out = Vec::new();
        let mut stream = PdfStreamWriter::new(
            &mut out,
            Size::a4(),
            Some(&registry),
            PdfOptions::default(),
            None,
            None,
        )
        .expect("stream writer");
        stream.add_document(0, &doc_a).expect("add doc a");
        stream.add_document(1, &doc_b).expect("add doc b");
        let written = stream.finish().expect("finish stream");
        assert_eq!(written, out.len());

        // One embedded TrueType program and one Type0 wrapper for the shared font.
        assert_eq!(count_token(&out, b"/FontFile2"), 1);
        assert_eq!(count_token(&out, b"/Subtype /Type0"), 1);
    }

    #[test]
    fn streaming_writer_keeps_distinct_embedded_fonts_distinct() {
        let inter_path = repo_font_path("Inter-Variable.ttf");
        let noto_path = repo_font_path("NotoSans-Regular.ttf");
        let inter_bytes = std::fs::read(&inter_path).expect("read inter");
        let noto_bytes = std::fs::read(&noto_path).expect("read noto");

        let mut registry = FontRegistry::new();
        let inter_name = registry
            .register_bytes(inter_bytes, Some(inter_path.to_string_lossy().as_ref()))
            .expect("register inter");
        let noto_name = registry
            .register_bytes(noto_bytes, Some(noto_path.to_string_lossy().as_ref()))
            .expect("register noto");

        let doc_a = text_page(&inter_name, "Inter sample");
        let doc_b = text_page(&noto_name, "Noto sample");

        let mut out = Vec::new();
        let mut stream = PdfStreamWriter::new(
            &mut out,
            Size::a4(),
            Some(&registry),
            PdfOptions::default(),
            None,
            None,
        )
        .expect("stream writer");
        stream.add_document(0, &doc_a).expect("add doc a");
        stream.add_document(1, &doc_b).expect("add doc b");
        let written = stream.finish().expect("finish stream");
        assert_eq!(written, out.len());

        // Two distinct embedded font programs for two distinct logical fonts.
        assert_eq!(count_token(&out, b"/FontFile2"), 2);
    }

    #[test]
    fn winansi_fallback_emits_font_fallback_known_loss() {
        let doc = one_page_document(vec![
            Command::SetFontName("Helvetica".to_string()),
            Command::SetFontSize(Pt::from_f32(12.0)),
            Command::DrawString {
                x: Pt::from_f32(72.0),
                y: Pt::from_f32(72.0),
                text: "A \u{2265} B and C \u{2264} D".to_string(),
            },
        ]);
        let mut options = PdfOptions::default();
        options.unicode_support = false;

        let path = temp_log_path("winansi_fallback");
        let logger = Arc::new(crate::debug::DebugLogger::new(&path).expect("debug logger"));
        let _ = document_to_pdf_with_metrics_and_registry_with_logs(
            &doc,
            None,
            None,
            &options,
            Some(logger.clone()),
            None,
        )
        .expect("pdf bytes");
        logger.flush();
        drop(logger);

        let log = std::fs::read_to_string(&path).expect("read debug log");
        assert!(log.contains("\"pdf.winansi.fallback\""));
        assert!(log.contains("\"FONT_FALLBACK_USED\""));
        let _ = std::fs::remove_file(path);
    }
}
