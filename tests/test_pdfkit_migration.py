"""Exercise the standalone migration example against the engine under test."""

from io import BytesIO
from pathlib import Path
import runpy
import subprocess
import sys

from PIL import Image
from pypdf import PdfReader
import pytest

EXAMPLE = Path(__file__).resolve().parents[1] / "examples" / "pdfkit_migration"
SCRIPT = EXAMPLE / "fullbleed_pdfkit.py"
kit = runpy.run_path(str(SCRIPT))


def test_report_preserves_page_break_and_numbering(tmp_path):
    options = {
        "--page-size": "A5",
        "margin-left": "13mm",
        "margin-top": "13mm",
        "margin-right": "13mm",
        "margin-bottom": "16mm",
        "footer-right": "Page [page] / [topage]",
    }
    path = EXAMPLE / "report.html"
    html = path.read_text(encoding="utf8")
    raw = kit["from_string"](html, False, options)
    assert raw == kit["from_file"](path, options=options)
    output = tmp_path / "report.pdf"
    assert kit["from_file"](path, output, options) is True
    assert output.read_bytes() == raw
    with pytest.raises(FileExistsError):
        kit["from_string"]("<p>Changed</p>", output)
    assert output.read_bytes() == raw

    first, second = PdfReader(BytesIO(raw), strict=True).pages
    for n, page in enumerate([first, second], 1):
        assert float(page.mediabox.width) == pytest.approx(419.53, abs=0.1)
        assert float(page.mediabox.height) == pytest.approx(595.28, abs=0.1)
        text = "".join(page.extract_text().split())
        assert f"Page{n}/2" in text
        assert ("Totalobserved57" in text) == (n == 1)
        assert ("Insidethepools" in text) == (n == 2)


def test_styles_and_relative_images_without_changing_directory(tmp_path):
    folder = tmp_path / "two words"
    folder.mkdir()
    Image.new("RGB", (10, 10), (30, 90, 120)).save(folder / "logo.png")
    source = folder / "test.html"
    source.write_text(
        '<img src="logo.png"><p>Hidden</p><b>Visible</b>', encoding="utf-8-sig"
    )
    css = tmp_path / "hide.css"
    css.write_text("p { display: none; }", encoding="utf8")
    options = {
        "page-size": "letter",
        "orientation": "landscape",
        "header-left": 'Bay "A" \\ [page]',
        "quiet": None,
    }
    start = Path.cwd()
    raw = kit["from_file"](source, css=[css], options=options)
    assert Path.cwd() == start
    [page] = PdfReader(BytesIO(raw)).pages
    assert (page.mediabox.width, page.mediabox.height) == (792, 612)
    text = "".join(page.extract_text().split())
    assert "Visible" in text and "Hidden" not in text
    assert 'Bay"A"\\1' in text
    assert any(image.image.size == (10, 10) for image in page.images)


def test_css_export_needs_no_installed_packages():
    css = subprocess.check_output(
        [
            sys.executable,
            "-I",
            "-S",
            str(SCRIPT),
            "-s",
            "A3",
            "-O",
            "Landscape",
            "-q",
            "-T",
            "9",
            "-L",
            ".5in",
            "-R",
            "12pt",
            "-B",
            "2cm",
            "--print-media-type",
            "--disable-javascript",
            "--encoding",
            "UTF-8",
            "--footer-center",
            "Sheet [page] of [topage]",
            "--print-css",
        ]
    ).decode("utf8")
    assert "size: A3 landscape;" in css
    assert "margin: 9mm 12pt 2cm .5in;" in css
    assert (
        '@bottom-center { content: "Sheet " counter(page) " of " counter(pages);' in css
    )


@pytest.mark.parametrize(
    "options",
    [
        {"cookie": ("user", "private-input")},
        {"encoding": "latin1"},
        {"enable-local-file-access": None},
        {"javascript-delay": "2000"},
        {"margin-right": "0; color: red"},
        {"margin-left": "-5mm"},
        {"footer-center": "[date]"},
        {"page-size": "A4", "--page-size": "Letter"},
        {"orientation": "sideways"},
        {"page-size": "unknown"},
    ],
)
def test_fail_before_writing(tmp_path, options):
    output = tmp_path / "out.pdf"
    with pytest.raises(ValueError) as exc:
        kit["from_string"]("<p>Content</p>", output, options)
    assert "private-input" not in str(exc.value)
    assert not output.exists()


@pytest.mark.parametrize(
    "html",
    [
        '<script>document.write("hello")</script>',
        '<meta name="pdfkit-page-size" content="A3">',
        '<link rel="stylesheet" href="print.css">',
        '<img src="https://example.invalid/logo.png">',
        "<base href='/assets/'>",
    ],
)
def test_unsupported_html_needs_a_deliberate_migration(html):
    with pytest.raises(ValueError):
        kit["from_string"](html)


def test_no_browser_or_url_input():
    with pytest.raises(ValueError, match="browser"):
        kit["from_url"]("https://example.invalid/")
    with pytest.raises(ValueError, match="local path"):
        kit["from_file"]("https://example.invalid/")
    with pytest.raises(TypeError):
        kit["from_file"](["one.html", "two.html"])
