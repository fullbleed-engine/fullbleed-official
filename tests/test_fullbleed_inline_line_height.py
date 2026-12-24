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


def _baselines(path, glyphs):
    import ctypes

    pdfium = pytest.importorskip("pypdfium2")
    raw = pytest.importorskip("pypdfium2.raw")
    values = []
    with pdfium.PdfDocument(path) as document:
        assert len(document) == 1
        page = document[0]
        text = page.get_textpage()
        try:
            for index in range(text.count_chars()):
                if text.get_text_range(index, 1) in glyphs:
                    x, y = ctypes.c_double(), ctypes.c_double()
                    assert raw.FPDFText_GetCharOrigin(text, index, ctypes.byref(x), ctypes.byref(y))
                    values.append((page.get_height() - y.value) / 0.75)
        finally:
            text.close()
            page.close()
    return values


def test_inline_block_uses_the_baseline_of_its_flex_child(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    # Issue #270. The small button has 3px less padding on both sides.
    # Read the actual text origins to distinguish baseline and bottom alignment.
    css = """
        @page { size: 300px 220px; margin: 0 }
        body { margin: 20px; font: 16px/20px sans-serif }
        .button { display: inline-block; margin-right: 12px }
        .small { padding: 8px }
        .large { padding: 11px }
        .flex { display: flex }
        .clipped { overflow: hidden }
    """
    engine = fullbleed.PdfEngine()

    def row(name, content, outer=""):
        html = "".join(
            f'<span class="button {outer}">{content.format(size=size, label=label)}</span>'
            for size, label in (("small", "Filter"), ("large", "New"))
        )
        path = tmp_path / f"{name}.pdf"
        path.write_bytes(bytes(engine.render_pdf(html, css)))
        left, right = _baselines(path, ("F", "N"))
        return left, right

    standard = row("block", '<div class="{size}">{label}</div>')
    assert standard[0] == pytest.approx(standard[1], abs=0.001)
    flex = '<div class="flex {size}">{label}</div>'
    nested = (
        '<div class="flex {size}">'
        '<span class="flex" style="align-items:center;min-height:20px">{label}</span></div>'
    )
    assert row("flex", flex) == pytest.approx(standard, abs=0.001)
    assert row("nested", nested) == pytest.approx(standard, abs=0.001)
    # Clipping the outer inline-block restores bottom-edge alignment.
    left, right = row("clipped", flex, "clipped")
    assert left - right == pytest.approx(3, abs=0.001)


@pytest.mark.parametrize(
    "rule, content, expected",
    [
        ("align-items:center;min-height:44px", "F", [55, 55]),
        ("flex-direction:column;justify-content:center;height:44px", "F", [55, 55]),
        ("align-items:flex-end;height:44px", "F", [67, 67]),
        ("flex-wrap:wrap;width:26px;row-gap:4px", "<div>Foo</div><div>Zoo</div>", [46, 70, 46]),
        ("", "<span>F<br>Z</span>", [46, 66, 46]),
        ("", "F<br>Z", [46, 66, 46]),
        ("", '<span style="height:22px;width:14px"></span>F', [43, 50]),
        ("height:20px", "", [56]),
    ],
)
def test_flex_baseline_uses_the_positioned_first_line(tmp_path, rule, content, expected):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    html = (
        f'<span class="button"><div style="display:flex;padding:8px;{rule}">{content}</div></span>'
        '<span class="button" style="padding:11px">N</span>'
    )
    css = """
        @page { size: 300px 220px; margin: 0 }
        body { margin: 20px; font: 16px/20px sans-serif }
        .button { display: inline-block; margin-right: 12px }
    """
    path = tmp_path / "baselines.pdf"
    path.write_bytes(bytes(fullbleed.PdfEngine().render_pdf(html, css)))
    assert _baselines(path, ("F", "Z", "N")) == pytest.approx(expected, abs=0.001)


def test_top_aligned_inline_flex_keeps_its_box_position(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    pypdf = pytest.importorskip("pypdf")
    html = '<div class="stage"><div class="node">AgBb</div></div>'
    css = """
        @page { size: 520px 200px; margin: 0 }
        * { box-sizing: border-box; margin: 0 }
        body { padding: 16px; font-size: 0; white-space: nowrap; line-height: 1.2 }
        .stage { display: inline-flex; vertical-align: top; align-items: center;
                 justify-content: center; width: 156px; height: 164px; font-size: 16px;
                 background: #f7fafc; border: 1px solid #cbd5e1 }
        .node { width: 126px; height: 68px; padding: 7px; border: 2px solid #577590;
                background: #e7f5ff }
    """
    path = tmp_path / "top-aligned.pdf"
    path.write_bytes(bytes(fullbleed.PdfEngine().render_pdf(html, css)))
    page, = pypdf.PdfReader(path).pages
    rectangles = [
        tuple(map(float, args))
        for args, operator in page.get_contents().operations
        if operator == b"re"
    ]
    # PDF coordinates are in points from the bottom left. The top edge must
    # stay at 16px even when the label's internal baseline is fractional.
    assert (12, 15, 117, 123) in rectangles
    assert (23.25, 51, 94.5, 51) in rectangles


def test_fractional_line_paint_keeps_positioned_text_and_list_layout(tmp_path):
    from importlib import resources

    font = resources.files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = fullbleed.PdfEngine(font_files=[str(font)])

    def baselines(name, html, rule):
        css = (
            "@page{size:460px 640px;margin:0}*{margin:0;padding:0}"
            "body{font-family:Inter;padding:20px 0 0 60px}" + rule
        )
        path = tmp_path / f"{name}.pdf"
        path.write_bytes(bytes(engine.render_pdf(html, css)))
        return _baselines(path, ("X",))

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
