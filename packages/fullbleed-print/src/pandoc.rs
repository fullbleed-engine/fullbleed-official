// SPDX-License-Identifier: MIT
//! Optional document readers. Pass input bytes and fixed options to Pandoc.
use crate::{Result, args::Format};
use std::{
    env,
    fmt::Write as _,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

fn version(stdout: &[u8]) -> Option<(u32, u32)> {
    let mut words = std::str::from_utf8(stdout)
        .ok()?
        .lines()
        .next()?
        .split_whitespace();
    match words.next()? {
        "pandoc" | "pandoc.exe" => {}
        _ => return None,
    }
    let mut digits = words.next()?.split('.');
    Some((digits.next()?.parse().ok()?, digits.next()?.parse().ok()?))
}

fn executable(minimum: (u32, u32)) -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    };
    // Use explicit, absolute PATH entries. Never search next to an input file.
    let required = format!("Pandoc {}.{} or newer", minimum.0, minimum.1);
    let path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("install {required} on PATH for this input format"))?;
    let output = Command::new(&path)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {}: {e}", path.display()))?;
    if !output.status.success() || version(&output.stdout).is_none_or(|v| v < minimum) {
        return Err(format!("this input needs {required}, check {}", path.display()).into());
    }
    Ok(path)
}

fn template() -> String {
    // A data URL avoids temporary files and the user's default HTML template.
    let mut value = String::from("--template=data:text/plain,");
    for byte in include_bytes!("../assets/manuscript.html") {
        write!(&mut value, "%{byte:02X}").unwrap();
    }
    value
}

pub fn convert(format: Format, input: &[u8], limit: usize) -> Result<String> {
    // Pandoc only applies --sandbox to --embed-resources from 3.6 on.
    let (reader, minimum) = match format {
        Format::Markdown => ("markdown-raw_html", (3, 3)),
        Format::Docx => ("docx", (3, 6)),
        Format::Odt => ("odt", (3, 6)),
        Format::Html => return Err("expected Pandoc input".into()),
    };
    let mut command = Command::new(executable(minimum)?);
    command
        .arg("--sandbox")
        .arg(format!("--from={reader}"))
        .args([
            "--to=html5",
            "--wrap=none",
            "--standalone",
            // Older Pandoc warns about a missing browser title even though
            // our fragment template only displays authored title metadata.
            "--variable=pagetitle:Document",
            "--fail-if-warnings",
        ])
        .arg(template());
    if format != Format::Markdown {
        command.arg("--embed-resources");
    }
    run(command, input, limit)
}

fn run(mut command: Command, input: &[u8], limit: usize) -> Result<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start Pandoc: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap().take(limit as u64 + 1);
    let mut bytes = Vec::new();

    // Drain stdout while feeding stdin to avoid deadlocking on a full pipe.
    std::thread::scope(|scope| -> Result<()> {
        let send = scope.spawn(move || stdin.write_all(input));
        let read = stdout.read_to_end(&mut bytes);
        if read.is_err() || bytes.len() > limit {
            let _ = child.kill();
        }
        drop(stdout);
        let status = child.wait()?;
        read?;
        if bytes.len() > limit {
            return Err("Pandoc output and CSS exceed 16 MiB".into());
        }
        if !status.success() {
            return Err(format!("Pandoc conversion failed ({status})").into());
        }
        send.join().map_err(|_| "Pandoc input failed")??;
        Ok(())
    })?;
    let html = String::from_utf8(bytes).map_err(|_| "Pandoc returned invalid UTF-8")?;
    if html.trim().is_empty() {
        return Err("Pandoc returned an empty document".into());
    }
    Ok(html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn reader_selection_uses_the_final_extension() {
        for (file, format) in [
            ("a.docx.txt", Format::Html),
            ("paper.ODT", Format::Odt),
            ("a.MarkDown", Format::Markdown),
            ("prose.md", Format::Markdown),
            ("one.DOCX", Format::Docx),
            ("-", Format::Html),
        ] {
            assert_eq!(Format::infer(Path::new(file)), format);
        }
    }

    #[test]
    fn compare_versions_numerically() {
        assert_eq!(version(b"pandoc.exe 3.6\r\nFeatures: ..."), Some((3, 6)));
        assert_eq!(version(b"pandoc 3.15.0.1\n..."), Some((3, 15)));
        assert_eq!(version(b"pandoc unknown"), None);
        assert_eq!(version(b"unrelated 3.15"), None);
        assert_eq!(version(b"pandoc 3"), None);
    }
}
