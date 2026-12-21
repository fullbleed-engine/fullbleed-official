// SPDX-License-Identifier: MIT
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn call(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fullbleed-print"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !stdin.is_empty() {
        child.stdin.take().unwrap().write_all(stdin).unwrap();
    }
    child.wait_with_output().unwrap()
}

#[test]
fn stdout_contains_a_repeatable_pdf() {
    let bytes = "<p>Fern Press · Paid in full</p>".as_bytes();
    let first = call(&["-", "-"], bytes);
    assert!(first.status.success(), "{:?}", first.stderr);
    assert!(first.stdout.starts_with(b"%PDF-"));
    assert!(first.stdout.trim_ascii_end().ends_with(b"%%EOF"));
    assert_eq!(first.stdout, call(&["-", "-"], bytes).stdout);
}

#[test]
fn missing_glyphs_do_not_write_partial_pdf_bytes() {
    let result = call(&["-", "-"], "<p>\u{10ffff}</p>".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("U+10FFFF"));
}

#[test]
fn launching_without_arguments_shows_help() {
    let result = call(&[], &[]);
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(result.stdout, call(&["--help"], &[]).stdout);
    assert!(String::from_utf8_lossy(&result.stdout).contains("fullbleed-print report.html"));
}

#[test]
fn bad_arguments_use_the_usage_status() {
    for args in [
        vec!["-"],
        vec!["--from", "html", "-"],
        vec!["--"],
        vec!["--css", "sheet.css"],
        vec![""],
        vec!["draft.txt"],
        vec!["a.html", "b.pdf", "c.pdf"],
        vec!["--dpi", "72", "-", "-"],
        vec!["--css", "--preview", "dir", "-", "-"],
        vec!["--preview", "a", "--preview", "b", "-", "x.pdf"],
        vec!["--preview", "a", "-", "-"],
        vec!["--preview", "a", "--dpi", "301", "-", "x.pdf"],
        vec!["--max-pages", "0", "-", "-"],
        vec!["--max-pages", "2", "--max-pages", "1", "-", "-"],
        vec!["--cat", "-", "-"],
        vec!["--from", "markdown", "--from", "html", "-", "-"],
        vec!["--from", "unknown", "-", "-"],
        vec!["-", "-", "--from"],
        vec!["--", "-"],
        vec!["demo", "x", "y"],
    ] {
        let result = call(&args, &[]);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.is_empty());
    }
}

#[test]
fn invalid_text_fails_before_output() {
    for input in [b" \n".as_slice(), b"\xff\xfe"] {
        let result = call(&["-", "-"], input);
        assert_eq!(result.status.code(), Some(1));
        assert!(!result.stderr.is_empty());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn output_is_refused_when_page_count_exceeds_limit() {
    let result = call(
        &["-", "-", "--max-pages", "1"],
        b"<div style='break-after:page'>One</div><div>Two</div>",
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("2 pages"));
}
