// SPDX-License-Identifier: MIT
use crate::{
    Result,
    args::{Format, Job},
    pandoc,
};
use fullbleed::{Asset, AssetBundle, AssetKind, FullBleed};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const TEXT_LIMIT: usize = 16 << 20;
const FONT_LIMIT: usize = 64 << 20;
const FONTS: &[(&str, &[u8])] = &[
    (
        "Inter-Variable.ttf",
        include_bytes!("../assets/Inter-Variable.ttf"),
    ),
    (
        "DMSerifDisplay-Regular.ttf",
        include_bytes!("../assets/DMSerifDisplay-Regular.ttf"),
    ),
    (
        "DMSerifDisplay-Italic.ttf",
        include_bytes!("../assets/DMSerifDisplay-Italic.ttf"),
    ),
    (
        "BebasNeue-Regular.ttf",
        include_bytes!("../assets/BebasNeue-Regular.ttf"),
    ),
];

fn read(path: &Path, stream: bool, budget: &mut usize, kind: &str) -> Result<Vec<u8>> {
    let mut reader: Box<dyn Read> = if stream {
        Box::new(io::stdin())
    } else {
        let f = fs::File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        if !f.metadata()?.is_file() {
            return Err(format!("expected a regular file at {}", path.display()).into());
        }
        Box::new(f)
    };
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take(*budget as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > *budget {
        return Err(format!("{kind} size limit exceeded at {}", path.display()).into());
    }
    *budget -= bytes.len();
    Ok(bytes)
}

fn text(path: &Path, stdin: bool, remaining: &mut usize) -> Result<String> {
    let bytes = read(path, stdin, remaining, "16 MiB document and CSS")?;
    let s = String::from_utf8(bytes)
        .map_err(|_| format!("{} must contain UTF-8 text", path.display()))?;
    Ok(s.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(s))
}

fn engine(extra: &[PathBuf]) -> Result<FullBleed> {
    let mut bundle = AssetBundle::default();
    let mut names = std::collections::HashSet::new();
    for &(name, data) in FONTS {
        names.insert(name.to_ascii_lowercase());
        bundle.add(Asset::new(
            name.to_owned(),
            AssetKind::Font,
            data.to_vec(),
            None,
            true,
        ));
    }
    let mut remaining = FONT_LIMIT;
    for path in extra {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("invalid font filename {}", path.display()))?;
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".ttf") || lower.ends_with(".otf")) || !names.insert(lower) {
            return Err(format!("use unique TTF or OTF font names, got {name}").into());
        }
        let bytes = read(path, false, &mut remaining, "64 MiB font")?;
        if bytes.is_empty() {
            return Err(format!("empty font {}", path.display()).into());
        }
        bundle.add(Asset::new(
            name.to_owned(),
            AssetKind::Font,
            bytes,
            None,
            true,
        ));
    }
    Ok(FullBleed::builder().register_bundle(bundle).build()?)
}

pub struct Output {
    pub engine: FullBleed,
    pub pdf: Vec<u8>,
    pub pages: usize,
}

pub fn print(job: &Job) -> Result<Output> {
    let mut remaining = TEXT_LIMIT;
    let stdin = job.input == Path::new("-");
    let mut css = String::from("body { font-family: Inter; }\n");
    if job.format != Format::Html {
        css.push_str(include_str!("../assets/manuscript.css"));
    }
    for file in &job.styles {
        css.push_str(&text(file, false, &mut remaining)?);
        css.push('\n');
    }
    let limit = remaining;
    let html = match job.format {
        Format::Html | Format::Markdown => {
            let source = text(&job.input, stdin, &mut remaining)?;
            if source.trim().is_empty() {
                return Err("empty document input".into());
            }
            if job.format == Format::Html {
                source
            } else {
                pandoc::convert(job.format, source.as_bytes(), limit)?
            }
        }
        Format::Docx | Format::Odt => {
            let source = read(&job.input, stdin, &mut remaining, "16 MiB document and CSS")?;
            pandoc::convert(job.format, &source, limit)?
        }
    };
    let engine = engine(&job.fonts)?;

    // This one-shot command resolves all CLI paths before moving to the
    // document directory. Only template image references use that directory.
    if let Some(parent) = job.input.parent().filter(|p| !p.as_os_str().is_empty()) {
        env::set_current_dir(parent)?;
    }
    let html = if job.format == Format::Markdown {
        crate::markdown::resolve(&html, limit)?
    } else {
        html
    };
    let (pdf, report, document) = engine.render_with_glyph_report_and_document(&html, &css)?;
    let pages = document.pages.len();
    if pages == 0 || pages > job.limit {
        return Err(format!("rendered {pages} pages, expected 1 to {}", job.limit).into());
    }
    let missing = report.missing();
    if !missing.is_empty() {
        let codes: Vec<_> = missing
            .iter()
            .take(8)
            .map(|g| format!("U+{:04X}", g.codepoint))
            .collect();
        return Err(format!(
            "missing glyphs for {}. Supply a font with --font FILE",
            codes.join(", ")
        )
        .into());
    }
    Ok(Output { engine, pdf, pages })
}
