# SPDX-License-Identifier: MIT
"""Quarto post-render hook. Print the HTML files produced by fullbleed-html."""

from html.parser import HTMLParser
from importlib.resources import files
import os
from pathlib import Path
import sys
from tempfile import NamedTemporaryFile


class Report(HTMLParser):
    """Read metadata without rewriting the finished, self-contained HTML."""

    def __init__(self, source):
        super().__init__()
        self.enabled = False
        self.title = ""
        self.lang = None
        self.in_title = False
        self.problems = set()
        self.feed(source)
        self.close()

    def handle_starttag(self, tag, attributes):
        attrs = dict(attributes)
        if tag == "html":
            self.lang = attrs.get("lang")
        elif tag == "meta" and attrs.get("name") == "fullbleed-format":
            self.enabled |= attrs.get("content") == "report-v1"
        elif tag == "title":
            self.in_title = True
        elif tag == "img":
            src = (attrs.get("src") or "").lower()
            if not src.startswith(("data:image/png", "data:image/jpeg", "data:image/svg+xml")):
                self.problems.add("embed the image as PNG, JPEG or SVG")
        elif tag == "link" and "stylesheet" in (attrs.get("rel") or "").lower().split():
            self.problems.add("keep embed-resources enabled for stylesheets")
        elif tag in ("iframe", "canvas", "video"):
            self.problems.add(f"replace <{tag}> with a static figure")

    def handle_data(self, text):
        if self.in_title:
            self.title += text

    def handle_endtag(self, tag):
        if tag == "title":
            self.in_title = False


def outputs():
    manifest = os.getenv("QUARTO_USE_FILE_FOR_PROJECT_OUTPUT_FILES")
    names = (Path(manifest).read_text(encoding="utf-8") if manifest
             else os.getenv("QUARTO_PROJECT_OUTPUT_FILES"))
    if names is None:
        raise ValueError("run quarto render from the project directory")
    root = Path(os.getenv("QUARTO_PROJECT_OUTPUT_DIR") or ".").resolve()
    paths = set()
    for name in names.splitlines():
        if not name.strip():
            continue
        path = Path(name)
        if path.suffix.lower() not in (".html", ".pdf"):
            continue
        if path.is_symlink() or not path.resolve().is_relative_to(root):
            raise ValueError(f"unexpected output path {path}")
        paths.add(path.resolve())
    return paths


def render(source, report):
    try:
        import fullbleed
    except ModuleNotFoundError as exc:
        raise ValueError(
            f"install Fullbleed in the Python environment used by Quarto ({sys.executable}). "
            "Run python -m pip install fullbleed==2.5.66 in that environment."
        ) from exc

    fonts = files("fullbleed_assets").joinpath("fonts")
    engine = fullbleed.PdfEngine(
        font_files=[str(fonts.joinpath(name)) for name in (
            "Inter-Variable.ttf", "NotoSans-Regular.ttf", "NotoSansSymbols2-Regular.ttf",
            "NotoSansMath-Regular.ttf",
        )],
        document_title=report.title.strip() or None,
        document_lang=report.lang,
    )
    data, missing = engine.render_pdf_with_glyph_report(source, "")
    if missing:
        codes = sorted({f"U+{item['codepoint']:04X}" for item in missing})
        raise ValueError("add a font covering " + ", ".join(codes[:12]))
    return data


def print_reports():
    paths = outputs()
    staged = {}
    try:
        for html in sorted(paths):
            if html.suffix.lower() != ".html":
                continue
            source = html.read_text(encoding="utf-8")
            report = Report(source)
            if not report.enabled:
                continue
            pdf = html.with_suffix(".pdf")
            if pdf in paths or pdf in staged or pdf.is_symlink():
                raise ValueError(f"another output uses {pdf.name}. Choose a separate output directory.")
            if report.problems:
                raise ValueError(f"{html.name} — " + ", ".join(sorted(report.problems)))
            try:
                data = render(source, report)
            except (ValueError, RuntimeError) as exc:
                raise ValueError(f"{html.name} — {exc}") from exc
            with NamedTemporaryFile(dir=pdf.parent, suffix=".tmp", delete=False) as output:
                staged[pdf] = Path(output.name)
                output.write(data)
        for pdf, temp in staged.items():
            temp.replace(pdf)
            if os.getenv("QUARTO_PROJECT_SCRIPT_QUIET") != "1":
                print(f"Fullbleed wrote {pdf}")
    finally:
        for temp in staged.values():
            temp.unlink(missing_ok=True)


if __name__ == "__main__":
    try:
        print_reports()
    except (OSError, ValueError, RuntimeError) as exc:
        sys.exit(f"Fullbleed could not finish the PDF. {exc}")
