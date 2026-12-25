// SPDX-License-Identifier: MIT
mod args;
mod markdown;
mod pandoc;
mod render;

use args::{Command, Job};
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const VERSION: &str = concat!(
    "fullbleed-print ",
    env!("CARGO_PKG_VERSION"),
    " (Fullbleed 2.5.62)"
);

fn new_dir(path: &Path) -> Result<()> {
    let dir = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(path)
        .map_err(|e| format!("cannot create directory {}: {e}", path.display()))?;
    Ok(())
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    file.write_all(data)
        .map_err(|e| format!("write failed at {}: {e}", path.display()))?;
    Ok(())
}

fn destination(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if absolute.try_exists()? {
        return Err(format!("{} already exists, choose a new path", path.display()).into());
    }
    if !absolute.parent().is_some_and(Path::is_dir) {
        return Err(format!("parent directory missing for {}", path.display()).into());
    }
    Ok(absolute)
}

fn demo(dir: PathBuf) -> Result<Job> {
    let dir = destination(&dir)?;
    new_dir(&dir)?;
    let input = dir.join("invoice.html");
    let css = dir.join("invoice.css");
    save(&input, include_bytes!("../assets/invoice.html"))?;
    save(&css, include_bytes!("../assets/invoice.css"))?;
    Ok(Job {
        input,
        format: args::Format::Html,
        styles: vec![css],
        fonts: vec![],
        output: dir.join("invoice.pdf"),
        preview: Some(dir.join("preview")),
        limit: 1,
        dpi: 96,
    })
}

fn print(job: Job) -> Result<()> {
    let preview = job.preview.as_deref().map(destination).transpose()?;
    let file = if job.output == Path::new("-") {
        if io::stdout().is_terminal() {
            return Err("redirect PDF stdout into a file or pipe it to a program".into());
        }
        None
    } else {
        let path = destination(&job.output)?;
        if preview.as_ref() == Some(&path) {
            return Err("choose separate PDF and preview paths".into());
        }
        Some(path)
    };

    let result = render::print(&job)?;
    let Some(path) = file else {
        let mut out = io::stdout().lock();
        out.write_all(&result.pdf)?;
        out.flush()?;
        return Ok(());
    };
    save(&path, &result.pdf)?;
    eprintln!(
        "{} ({} {}, {} bytes)",
        job.output.display(),
        result.pages,
        if result.pages == 1 { "page" } else { "pages" },
        result.pdf.len()
    );
    if let Some(dir) = preview {
        let images = result
            .engine
            .render_finalized_pdf_image_pages(&path, job.dpi)?;
        if images.len() != result.pages {
            return Err("preview count differs from the saved PDF page count".into());
        }
        new_dir(&dir)?;
        for (index, image) in images.iter().enumerate() {
            save(&dir.join(format!("page-{}.png", index + 1)), image)?;
        }
        eprintln!("Previews saved in {}", dir.display());
    }
    Ok(())
}

fn execute(command: Command) -> Result<()> {
    match command {
        Command::Help => print!("{VERSION}\n\n{}", args::HELP),
        Command::Version => println!("{VERSION}"),
        Command::Licenses => println!(
            "{}\n{}",
            include_str!("../LICENSE"),
            include_str!("../THIRD_PARTY_LICENSES.md")
        ),
        Command::Demo(path) => print(demo(path)?)?,
        Command::Print(job) => print(job)?,
    }
    Ok(())
}

fn main() -> ExitCode {
    let command = match args::parse(env::args_os().skip(1).collect()) {
        Ok(command) => command,
        Err(err) => {
            eprintln!("fullbleed-print: {err}\nRun fullbleed-print --help for usage.");
            return ExitCode::from(2);
        }
    };
    let worker = std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || execute(command));
    let result = match worker {
        Ok(handle) => handle
            .join()
            .unwrap_or_else(|_| Err("renderer stopped unexpectedly".into())),
        Err(err) => Err(err.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fullbleed-print: {err}");
            ExitCode::FAILURE
        }
    }
}
