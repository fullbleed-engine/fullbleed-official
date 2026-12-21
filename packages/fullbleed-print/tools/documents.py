#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Exercise the optional Pandoc path using the extracted release program."""

import os
from pathlib import Path
import shutil
import subprocess
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def verify(run, cwd, samples, pandoc):
    def check(condition, reason):
        if not condition:
            raise RuntimeError(reason)

    def reader(*args):
        result = subprocess.run(
            [pandoc, *args], capture_output=True, cwd=folder, timeout=60, check=True,
        )
        return result.stdout

    folder = cwd / "Field notes"
    folder.mkdir()
    for name in ("counts.html", "activity.md"):
        shutil.copyfile(ROOT / "examples" / name, folder / name)
    run("Field notes/counts.html", "counts.pdf", "--preview", "bars", "--dpi", "180")
    chart = (cwd / "bars/page-1.png").read_bytes()
    (folder / "counts.png").write_bytes(chart)
    version = reader("--version").decode().splitlines()[0]
    setup = {"PATH": str(pandoc.parent) + os.pathsep + os.environ.get("PATH", "")}
    for ext in ("md", "docx", "odt"):
        filename = f"activity.{ext}"
        if ext != "md":
            reader("activity.md", "-o", filename)
            with ZipFile(folder / filename) as doc:
                check(any(doc.read(n) == chart for n in doc.namelist() if n.endswith(".png")),
                      "test archive lacks chart")
        raw = (folder / filename).read_bytes()
        (samples / filename).write_bytes(raw)
        output = f"activity-{ext}.pdf"
        run("Field notes/" + filename, output, "--preview", ext, "--max-pages", "1", env=setup)
        pdf = (cwd / output).read_bytes()
        check(pdf.startswith(b"%PDF-") and b"/Image" in pdf, f"missing {ext} chart")
        run("Field notes/" + filename, env=setup)
        inferred = folder / "activity.pdf"
        check(inferred.read_bytes() == pdf, f"{ext} one-file output differs")
        inferred.unlink()
        proof = (cwd / ext / "page-1.png").read_bytes()
        check(proof.startswith(b"\x89PNG\r\n\x1a\n"), "missing proof")
        (samples / output).write_bytes(pdf)
        (samples / f"activity-{ext}.png").write_bytes(proof)
        # The original Markdown has a relative image path. Stdin resolves
        # paths from the current directory. Office inputs carry the PNG.
        if ext == "md":
            raw = raw.replace(b"(counts.png)", b"(Field%20notes/counts.png)")
        direct = run("--from", ext, "-", "-", stdin=raw, env=setup)
        check(direct == pdf, f"{ext} file and stdin differ")

    (samples / "counts.png").write_bytes(chart)
    run("-", "missing.pdf", "--from", "md", stdin=b"![chart](missing.png)", env=setup, status=1)
    run("-", "linked.pdf", "--from", "md", stdin=b"![chart](https://example.invalid/remote.png)", env=setup, status=1)
    run("-", "bad-word.pdf", "--from", "docx", stdin=b"Not an archive", env=setup, status=1)
    run("-", "bad-odt.pdf", "--from", "odt", stdin=b"Not an archive", env=setup, status=1)
    check(not any((cwd / name).exists() for name in [
        "missing.pdf", "linked.pdf", "bad-word.pdf", "bad-odt.pdf"
    ]), "failed import left a PDF")

    (cwd / "short.css").write_text("h2 { break-before: page }", encoding="utf8")
    run("-", "-", "--from", "markdown", "--css", "short.css", "--max-pages", "1",
        stdin=b"First page.\n\n## Second page", env=setup, status=1)
    no_reader = {"PATH": ""}
    run("-", "-", "--from", "markdown", stdin=b"Text", env=no_reader, status=1)
    (cwd / "plain.md").write_bytes(b"<p>Plain</p>")
    html = run("plain.md", "-", "--from", "html", env=no_reader)
    check(html.startswith(b"%PDF-"), "HTML required Pandoc")
    return version
