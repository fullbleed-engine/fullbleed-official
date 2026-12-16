//! Inspect final text and selected fonts without running layout again.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::{Command, Document, FontRegistry, GlyphCoverageReport, pdf, text_shape};

/// Diagnostics for one row of a compiled binding batch.
#[derive(Debug, Clone)]
pub struct CompiledRecordReport {
    /// Zero-based position in the input columns.
    pub record_index: usize,
    /// Zero-based position of this record's first page in the combined PDF.
    pub page_offset: usize,
    pub page_count: usize,
    /// Missing registered glyphs and substitutions in WinAnsi text.
    ///
    /// Fixed bindings keep their compiled fonts; another registered font does
    /// not cover a character unless the output actually selects that font.
    /// Standard fonts use the writer's encoding map. Text converted to images
    /// is outside the scope of this check.
    /// This is character coverage, not a shaping, layout, or conformance check.
    pub glyph_report: GlyphCoverageReport,
}

/// Ordered record diagnostics returned alongside a compiled batch's PDF bytes.
#[derive(Debug, Clone, Default)]
pub struct CompiledBatchReport {
    pub page_count: usize,
    pub records: Vec<CompiledRecordReport>,
}

impl CompiledBatchReport {
    pub(crate) fn push(&mut self, page_count: usize, glyph_report: GlyphCoverageReport) {
        self.records.push(CompiledRecordReport {
            record_index: self.records.len(),
            page_offset: self.page_count,
            page_count,
            glyph_report,
        });
        self.page_count = self.page_count.saturating_add(page_count);
    }
}

struct TextRun {
    font: Arc<str>,
    text: Arc<str>,
    // Only page-local text can receive a compiled flow override.
    location: Option<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct CoveragePlan {
    runs: Vec<TextRun>,
}

impl CoveragePlan {
    pub(crate) fn new(document: &Document) -> Self {
        let mut plan = Self::default();
        Self::visit(document, &mut |font, text, location| {
            plan.runs.push(TextRun {
                font: font.clone(),
                text: Arc::from(text),
                location,
            });
        });
        plan
    }

    // A single render can check final text without keeping another copy of it.
    // Compiled batches keep the same traversal as a reusable binding plan.
    fn visit(document: &Document, visit: &mut impl FnMut(&Arc<str>, &str, Option<(usize, usize)>)) {
        let mut forms = HashMap::new();
        let mut active_forms = HashSet::new();
        for (page, source) in document.pages.iter().enumerate() {
            Self::commands(
                visit,
                &source.commands,
                Some(page),
                &mut forms,
                &mut active_forms,
            );
        }
    }

    fn commands<'a>(
        visit: &mut impl FnMut(&Arc<str>, &str, Option<(usize, usize)>),
        commands: &'a [Command],
        page: Option<usize>,
        forms: &mut HashMap<&'a str, &'a [Command]>,
        active_forms: &mut HashSet<&'a str>,
    ) {
        // PDF page and Form content streams start with independent text state.
        let mut font = Arc::<str>::from("Helvetica");
        let mut stack = Vec::new();
        for (index, command) in commands.iter().enumerate() {
            match command {
                Command::SaveState => stack.push(font.clone()),
                Command::RestoreState => {
                    if let Some(saved) = stack.pop() {
                        font = saved;
                    }
                }
                Command::SetFontName(name) => font = Arc::from(name.as_str()),
                Command::DrawString { text, .. } | Command::DrawStringTransformed { text, .. } => {
                    visit(&font, text.as_str(), page.map(|page| (page, index)));
                }
                Command::DefineForm {
                    resource_id,
                    commands,
                    ..
                }
                | Command::DefineIsolatedForm {
                    resource_id,
                    commands,
                    ..
                } => {
                    forms.insert(resource_id, commands);
                }
                Command::DrawForm { resource_id, .. }
                | Command::DrawFilteredForm { resource_id, .. } => {
                    Self::form(visit, resource_id, forms, active_forms);
                }
                Command::DrawMaskedForm {
                    resource_id,
                    layers,
                    ..
                } => {
                    Self::form(visit, resource_id, forms, active_forms);
                    for layer in layers {
                        Self::form(visit, &layer.resource_id, forms, active_forms);
                    }
                }
                _ => {}
            }
        }
    }

    fn form<'a>(
        visit: &mut impl FnMut(&Arc<str>, &str, Option<(usize, usize)>),
        name: &'a str,
        forms: &mut HashMap<&'a str, &'a [Command]>,
        active_forms: &mut HashSet<&'a str>,
    ) {
        if let Some(commands) = forms.get(name).copied() {
            // A recursive Form does not introduce another encodable text run.
            if active_forms.insert(name) {
                Self::commands(visit, commands, None, forms, active_forms);
                active_forms.remove(name);
            }
        }
    }

    pub(crate) fn fixed(
        &self,
        coverage: &mut FontCoverage<'_>,
        slots: &HashMap<String, usize>,
        columns: &[&[String]],
        row: usize,
    ) -> GlyphCoverageReport {
        let mut report = GlyphCoverageReport::default();
        for run in &self.runs {
            let text = pdf::instantiate_binding_text(&run.text, slots, columns, row);
            coverage.record(&run.font, &text, &mut report);
        }
        report
    }

    pub(crate) fn reflow(
        &self,
        coverage: &mut FontCoverage<'_>,
        overrides: &[Vec<pdf::CompiledFlowTextOverride>],
    ) -> GlyphCoverageReport {
        let mut report = GlyphCoverageReport::default();
        for run in &self.runs {
            let text = run
                .location
                .and_then(|(page, command)| {
                    let page_overrides = overrides.get(page)?;
                    let index = page_overrides
                        .binary_search_by_key(&command, |item| item.command)
                        .ok()?;
                    Some(page_overrides[index].text.as_ref())
                })
                .unwrap_or(&run.text);
            coverage.record(&run.font, text, &mut report);
        }
        report
    }
}

pub(crate) struct FontCoverage<'a> {
    registry: &'a FontRegistry,
    supported: HashMap<(Arc<str>, char), bool>,
    options: &'a pdf::PdfOptions,
    win_ansi: HashMap<Arc<str>, bool>,
}

impl<'a> FontCoverage<'a> {
    pub(crate) fn new(registry: &'a FontRegistry, options: &'a pdf::PdfOptions) -> Self {
        Self {
            registry,
            supported: HashMap::new(),
            options,
            win_ansi: HashMap::new(),
        }
    }

    pub(crate) fn record_standard_text(
        &mut self,
        document: &Document,
        report: &mut GlyphCoverageReport,
    ) {
        // Registered font fallback is already checked during ordinary layout.
        // Wait for final paint commands to check encoding so generated content,
        // page bands and rendered forms use their actual selected fonts.
        CoveragePlan::visit(document, &mut |font, encoded, _| {
            if !encoded.is_ascii() && self.uses_win_ansi(font) {
                let (_, text) = text_shape::decode_shape_options(encoded);
                record_win_ansi(font, text, report);
            }
        });
    }

    fn uses_win_ansi(&mut self, font: &Arc<str>) -> bool {
        *self
            .win_ansi
            .entry(font.clone())
            .or_insert_with(|| pdf::uses_win_ansi(self.registry, self.options, font))
    }

    fn record(&mut self, font: &Arc<str>, text: &str, report: &mut GlyphCoverageReport) {
        let (_, text) = text_shape::decode_shape_options(text);
        if self.uses_win_ansi(font) {
            record_win_ansi(font, text, report);
            return;
        }
        for ch in text.chars().filter(|ch| !ch.is_ascii_control()) {
            let supported = self
                .supported
                .entry((font.clone(), ch))
                .or_insert_with(|| self.registry.map_glyph_id_for_char(font, ch) != 0);
            if !*supported {
                report.record_missing(ch, vec![font.to_string()]);
            }
        }
    }
}

fn record_win_ansi(font: &str, text: &str, report: &mut GlyphCoverageReport) {
    use crate::pdf_encodings::{WinAnsiChar, encode_win_ansi_char};

    for ch in text.chars().filter(|ch| !ch.is_ascii()) {
        match encode_win_ansi_char(ch) {
            WinAnsiChar::Byte(_) => {}
            WinAnsiChar::Replacement | WinAnsiChar::AsciiFallback(_) => {
                report.record_missing(ch, vec![font.to_owned()]);
            }
        }
    }
}
