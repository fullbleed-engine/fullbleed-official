// SPDX-License-Identifier: MIT
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Html,
    Markdown,
    Docx,
    Odt,
}

impl Format {
    pub fn named(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "html" | "htm" => Some(Self::Html),
            "md" | "markdown" => Some(Self::Markdown),
            "docx" => Some(Self::Docx),
            "odt" => Some(Self::Odt),
            _ => None,
        }
    }

    pub fn infer(path: &Path) -> Self {
        Self::from_extension(path).unwrap_or(Self::Html)
    }

    fn from_extension(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|s| s.to_str())
            .and_then(Self::named)
    }
}

pub const HELP: &str = "\
Print trusted local documents to PDF.

Usage:
  fullbleed-print INPUT [OUTPUT.pdf] [OPTIONS]
  fullbleed-print - - [OPTIONS]
  fullbleed-print demo [DIRECTORY]

HTML works by itself. Markdown (.md, .markdown) needs Pandoc 3.3 or newer
on PATH. Word (.docx) and OpenDocument (.odt) need Pandoc 3.6 or newer.
These formats are typeset from their content with a print stylesheet.

Omit OUTPUT.pdf to save next to the input (report.html becomes report.pdf).
Use - for stdin or stdout. Stdin needs an output path or a second -.
Files and preview directories must be new. Run without arguments for help.
Relative image paths start in the input file's directory or, for stdin,
the current directory. Only print trusted input. HTML can read local images.

Options:
  --from FORMAT     html, markdown, docx or odt. Stdin defaults to HTML.
  --css FILE        Append a UTF-8 stylesheet. Repeat to cascade styles.
  --font FILE       Register a local TTF or OTF font. Repeat for more fonts.
  --max-pages N     Fail after layout if more than N pages (default 1000).
  --preview DIR     Also save page-1.png, page-2.png, ... from the saved PDF.
  --dpi N           Preview resolution, 36 to 300 (default 96).
  --                Treat remaining arguments as paths.
  --version         Show command and rendering engine versions.
  --licenses        Print license notices for the program, fonts and libraries.
  -h, --help        Show help.

Examples:
  fullbleed-print demo
  fullbleed-print report.html
  fullbleed-print report.html draft.pdf --css print.css --preview pages
  fullbleed-print draft.docx article.pdf --max-pages 8
  fullbleed-print - letter.pdf --from markdown --font Brand.ttf
";

pub enum Command {
    Help,
    Licenses,
    Version,
    Demo(PathBuf),
    Print(Job),
}

pub struct Job {
    pub input: PathBuf,
    pub format: Format,
    pub output: PathBuf,
    pub styles: Vec<PathBuf>,
    pub fonts: Vec<PathBuf>,
    pub limit: usize,
    pub preview: Option<PathBuf>,
    pub dpi: u32,
}

fn value(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<OsString, String> {
    args.next()
        .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
        .ok_or_else(|| format!("{flag} needs a value"))
}

pub fn parse(args: Vec<OsString>) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Help);
    }
    if let [one] = &args[..] {
        match one.to_str() {
            Some("--help" | "-h") => return Ok(Command::Help),
            Some("--version" | "-V") => return Ok(Command::Version),
            Some("--licenses") => return Ok(Command::Licenses),
            _ => {}
        }
    }
    if args.first().is_some_and(|arg| arg == "demo") {
        return match args.as_slice() {
            [_] => Ok(Command::Demo("fullbleed-demo".into())),
            [_, dir] if !dir.is_empty() && !dir.to_string_lossy().starts_with('-') => {
                Ok(Command::Demo(dir.into()))
            }
            _ => Err("usage: fullbleed-print demo [DIRECTORY]".into()),
        };
    }

    let mut args = args.into_iter();
    let mut files = vec![];
    let mut styles = vec![];
    let mut fonts = vec![];
    let mut from = None;
    let mut limit = None;
    let mut preview = None;
    let mut dpi = None;
    while let Some(arg) = args.next() {
        let label = arg.to_string_lossy();
        match label.as_ref() {
            "--" => {
                files.extend(args.by_ref());
                break;
            }
            "--from" if from.is_none() => {
                let name = value(&mut args, &label)?;
                from = Some(
                    Format::named(&name.to_string_lossy())
                        .ok_or("--from expects html, markdown, docx or odt")?,
                );
            }
            "--css" => styles.push(value(&mut args, &label)?.into()),
            "--font" => fonts.push(value(&mut args, &label)?.into()),
            "--preview" if preview.is_none() => {
                let dir = value(&mut args, &label)?;
                if dir == "-" {
                    return Err("--preview needs a directory name".into());
                }
                preview = Some(dir.into());
            }
            "--max-pages" if limit.is_none() => {
                let n = value(&mut args, &label)?;
                limit = Some(
                    n.to_string_lossy()
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=10_000).contains(n))
                        .ok_or("--max-pages must be 1 to 10000")?,
                );
            }
            "--dpi" if dpi.is_none() => {
                let n = value(&mut args, &label)?;
                dpi = Some(
                    n.to_string_lossy()
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (36..=300).contains(n))
                        .ok_or("--dpi must be 36 to 300")?,
                );
            }
            "--from" | "--max-pages" | "--preview" | "--dpi" => {
                return Err(format!("duplicate {label}"));
            }
            "-" => files.push(arg),
            s if s.starts_with('-') => return Err(format!("unknown option {label}")),
            _ => files.push(arg),
        }
    }
    if files.iter().any(|path| path.is_empty()) {
        return Err("paths cannot be empty".into());
    }
    let (input, output) = match files.as_slice() {
        [input, output] => (Path::new(input), PathBuf::from(output)),
        [input] if input == "-" => return Err("stdin needs a PDF output path or -".into()),
        [input] => {
            let path = Path::new(input);
            if from.is_none() && Format::from_extension(path).is_none() {
                return Err("unknown input format, specify --from or a PDF output path".into());
            }
            (path, path.with_extension("pdf"))
        }
        _ => return Err("expected an input and optional PDF output, or demo".into()),
    };
    if dpi.is_some() && preview.is_none() {
        return Err("--dpi requires --preview DIR".into());
    }
    if output == Path::new("-") && preview.is_some() {
        return Err("--preview requires a PDF file as the output".into());
    }
    Ok(Command::Print(Job {
        input: input.into(),
        format: from.unwrap_or_else(|| Format::infer(input)),
        output,
        styles,
        fonts,
        preview,
        limit: limit.unwrap_or(1000),
        dpi: dpi.unwrap_or(96),
    }))
}
