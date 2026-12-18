"""Read saved PDFs to catch line-height changes caused by inline authoring."""
from pathlib import Path
import runpy

import fullbleed
import pytest


def test_inline_line_height_and_pagination_with_independent_reader(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    for dependency in ("pypdfium2", "PIL"):
        pytest.importorskip(dependency)
    script = Path(__file__).resolve().parents[1] / "tools/smoke_inline_line_height.py"
    report = runpy.run_path(str(script))["check"](tmp_path / "inline-line-height")
    assert report["ok"] and len(report["cases"]) == 380


def test_fractional_line_paint_keeps_positioned_text_and_list_layout(tmp_path):
    import ctypes
    from importlib import resources

    pdfium = pytest.importorskip("pypdfium2")
    raw = pytest.importorskip("pypdfium2.raw")
    font = resources.files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = fullbleed.PdfEngine(font_files=[str(font)])

    def baselines(name, html, rule):
        css = (
            "@page{size:460px 640px;margin:0}*{margin:0;padding:0}"
            "body{font-family:Inter;padding:20px 0 0 60px}" + rule
        )
        path = tmp_path / f"{name}.pdf"
        path.write_bytes(bytes(engine.render_pdf(html, css)))
        values = []
        with pdfium.PdfDocument(path) as document:
            assert len(document) == 1
            page = document[0]
            text = page.get_textpage()
            try:
                for index in range(text.count_chars()):
                    if text.get_text_range(index, 1) == "X":
                        x, y = ctypes.c_double(), ctypes.c_double()
                        assert raw.FPDFText_GetCharOrigin(text, index, ctypes.byref(x), ctypes.byref(y))
                        values.append((page.get_height() - y.value) / 0.75)
            finally:
                text.close()
                page.close()
        return values

    # A 24px Inter line advances 33.6px, with an integral 25px paint baseline.
    assert baselines(
        "blocks", "<p>X</p>" * 6, "p{font-size:24px;line-height:1.4}"
    ) == pytest.approx([45, 79, 112, 146, 179, 213], abs=0.001)
    # List markers share a baseline with their text. Snapping the layout
    # baseline before the marker is aligned shifts the second and third rows.
    assert baselines(
        "list", "<ol>" + "<li>X</li>" * 6 + "</ol>", "li{font-size:24px;line-height:33.8px}"
    ) == pytest.approx([45, 79, 113, 146, 180, 214], abs=0.001)
    # An independently positioned run retains the phase of the bottom edge.
    assert baselines(
        "positioned",
        "<div>Q<span>X</span></div>",
        "div{position:relative;height:68px;width:120px;font-size:24px;line-height:29.2px}"
        "span{position:absolute;right:4px;bottom:4px}",
    ) == pytest.approx([78], abs=0.001)
