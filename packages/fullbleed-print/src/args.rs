// SPDX-License-Identifier: MIT
use std::{ffi::OsString, path::PathBuf};

pub const HELP: &str = "\
Print trusted local HTML and CSS to PDF.

Usage:
  fullbleed-print INPUT.html OUTPUT.pdf [OPTIONS]
  fullbleed-print - - [OPTIONS]
  fullbleed-print demo [DIRECTORY]

Use - for stdin or stdout. Files and preview directories must be new.
Relative image paths start in the input file's directory or, for stdin,
the current directory. Only print trusted input. HTML can read local images.

Options:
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
  fullbleed-print report.html report.pdf --css print.css --preview pages
  fullbleed-print - letter.pdf --font Brand.ttf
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
            "--max-pages" | "--preview" | "--dpi" => return Err(format!("duplicate {label}")),
            "-" => files.push(arg),
            s if s.starts_with('-') => return Err(format!("unknown option {label}")),
            _ => files.push(arg),
        }
    }
    let [input, output] = files.as_slice() else {
        return Err("expected an HTML input and PDF output, or demo".into());
    };
    if input.is_empty() || output.is_empty() {
        return Err("paths cannot be empty".into());
    }
    if dpi.is_some() && preview.is_none() {
        return Err("--dpi requires --preview DIR".into());
    }
    if output == "-" && preview.is_some() {
        return Err("--preview requires a PDF file as the output".into());
    }
    Ok(Command::Print(Job {
        input: input.into(),
        output: output.into(),
        styles,
        fonts,
        preview,
        limit: limit.unwrap_or(1000),
        dpi: dpi.unwrap_or(96),
    }))
}
