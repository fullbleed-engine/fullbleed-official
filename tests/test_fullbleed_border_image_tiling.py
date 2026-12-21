import base64
import io
from pathlib import Path
import runpy

import fullbleed
import pypdfium2 as pdfium
import pytest
from PIL import Image
from pypdf import PdfReader


def test_border_image_space_tiles_and_center_scale_fallbacks(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    script = Path(__file__).resolve().parents[1] / "tools/smoke_border_image_tiling.py"
    report = runpy.run_path(str(script))["check"](tmp_path)
    assert report["ok"], [case["name"] for case in report["cases"] if not case["ok"]]


@pytest.mark.parametrize(
    "angle,stops,repeat,points",
    [
        # The first and last samples are in the corner slices.
        ("to right", "red 0px 12px, blue 12px 24px", "stretch", [(x, 6) for x in range(6, 144, 12)]),
        ("to bottom", "red 0% 12.5%, blue 12.5% 25%", "stretch", [(72, y) for y in range(6, 96, 12)]),
        # The first red band starts before the source image and repeats at x=6.
        ("to right", "red -18px -6px, blue -6px 6px", "stretch", [(x, 48) for x in range(12, 132, 12)]),
        # With a 6px border, the 120px-wide source strip rounds to two
        # 66px tiles. Each must carry all ten cycles of the source strip.
        (
            "to right",
            "red 0px 6px, blue 6px 12px",
            "round stretch",
            [(6 + tile * 66 + (i + 0.5) * 3.3, 3) for tile in range(2) for i in range(20)],
        ),
    ],
    ids=["horizontal-length", "vertical-percentage", "shifted-origin", "round-horizontal"],
)
def test_repeating_linear_gradient_is_resolved_before_border_slicing(angle, stops, repeat, points):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    width = 6 if repeat.startswith("round") else 12
    css = f"""
        @page {{ size: 144px 96px; margin: 0 }}
        body {{ margin: 0 }}
        div {{ box-sizing: border-box; width: 144px; height: 96px;
               border: {width}px solid black;
               border-image-source: repeating-linear-gradient({angle}, {stops});
               border-image-slice: 12 fill;
               border-image-repeat: {repeat}; }}
    """
    html = "<html><body><div></div></body></html>"
    engine = fullbleed.PdfEngine()
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    doc = pdfium.PdfDocument(data)
    try:
        page = doc[0]
        bitmap = page.render(scale=4)
        try:
            image = bitmap.to_pil().convert("RGB")
        finally:
            bitmap.close()
            page.close()
    finally:
        doc.close()
    colors = [image.getpixel((round(3 * x), round(3 * y))) for x, y in points]
    assert colors == [(255, 0, 0), (0, 0, 255)] * (len(points) // 2)


def _solid_slices(repeat, width=111, height=79, border=6):
    image = Image.new("RGB", (9, 9), "#176349")
    # A uniform middle slice bordered by contrasting opaque slices.
    image.paste("#e8a042", (3, 3, 6, 6))
    image.paste("#d93648", (3, 0, 6, 3))
    image.paste("#105a93", (3, 6, 6, 9))
    stream = io.BytesIO()
    image.save(stream, "PNG")
    encoded = base64.b64encode(stream.getvalue()).decode("ascii")
    css = f"""
        @page {{ size: {width}px {height}px; margin: 0 }}
        * {{ margin: 0; box-sizing: border-box }}
        div {{ width: {width}px; height: {height}px; background: white;
               border: {border}px solid transparent;
               border-image: url(data:image/png;base64,{encoded}) 3 fill / 1 / 0 {repeat}; }}
    """
    return "<div></div>", css


@pytest.mark.parametrize("repeat", ["repeat", "round", "round repeat", "repeat round"])
def test_solid_border_slices_have_no_internal_seams(repeat):
    # At 96 dpi the center is 99x67 pixels. Six-pixel tiles have fractional
    # boundaries for both centered repetition and rescaling to fit.
    html, css = _solid_slices(repeat)
    engine = fullbleed.PdfEngine()
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    native = Image.open(io.BytesIO(bytes(engine.render_image_pages(html, css, 96)[0]))).convert("RGB")
    with pdfium.PdfDocument(data) as document:
        page = document[0]
        bitmap = page.render(scale=4)
        try:
            pdf = bitmap.to_pil().convert("RGB")
        finally:
            bitmap.close()
            page.close()
    for image, scale in [(native, 1), (pdf, 3)]:
        assert image.size == (111 * scale, 79 * scale)
        for bounds, color in [
            ((7, 7, 104, 72), (232, 160, 66)),
            ((7, 1, 104, 5), (217, 54, 72)),
            ((1, 7, 5, 72), (23, 99, 73)),
        ]:
            region = image.crop(tuple(x * scale for x in bounds))
            assert region.getcolors(1) == [(region.width * region.height, color)]


@pytest.mark.parametrize("repeat,axis", [("space round", 0), ("repeat space", 1)])
def test_solid_border_slice_keeps_intentional_gaps(repeat, axis):
    # Distribute nine pixels of free space around three larger center tiles.
    html, css = _solid_slices(repeat, width=109, height=109, border=20)
    engine = fullbleed.PdfEngine()
    image = Image.open(io.BytesIO(bytes(engine.render_image_pages(html, css, 96)[0]))).convert("RGB")
    for offset, expected in [(31, (232, 160, 66)), (43, (255, 255, 255)), (54, (232, 160, 66))]:
        point = (offset, 54) if axis == 0 else (54, offset)
        assert image.getpixel(point) == expected


@pytest.mark.parametrize("side,count", [("119.999", 5), ("120", 6), ("120.001", 6)])
def test_border_image_space_counts_scaled_edges_and_fill(side, count):
    # A 5px slice scaled by a 10pt / 3px border is exactly 50/3 pt.
    # Rounding its width to 16.667pt before counting loses the sixth tile.
    tile = Image.new("RGB", (11, 11), "#16786a")
    tile.paste("#ed6944", (3, 3, 8, 8))
    stream = io.BytesIO()
    tile.save(stream, "PNG")
    encoded = base64.b64encode(stream.getvalue()).decode("ascii")
    css = f"""
        @page {{ size: 150pt 150pt; margin: 0 }}
        * {{ margin: 0; padding: 0 }}
        div {{ box-sizing: border-box; width: {side}pt; height: {side}pt;
               border: 10pt solid transparent; background: white;
               border-image: url(data:image/png;base64,{encoded}) 3 fill / 10pt space }}
    """
    html = "<div></div>"
    engine = fullbleed.PdfEngine()
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    native = Image.open(io.BytesIO(bytes(engine.render_image_pages(html, css, 144)[0]))).convert("RGB")
    with pdfium.PdfDocument(data) as document:
        page = document[0]
        bitmap = page.render(scale=2)
        try:
            pdf = bitmap.to_pil().convert("RGB")
        finally:
            bitmap.close()
            page.close()

    for image in (native, pdf):
        # At 144 dpi, (22, 22) is inside the outer gap if only five fit.
        for point, color in [
            ((22, 10), (22, 120, 106)),
            ((10, 22), (22, 120, 106)),
            ((22, 22), (237, 105, 68)),
        ]:
            assert image.getpixel(point) == (color if count == 6 else (255, 255, 255))
        if side == "120":
            assert image.crop((21, 21, 219, 219)).getcolors(1) == [(198 * 198, (237, 105, 68))]


def test_repeat_preserves_fractional_slice_spacing_in_the_pdf():
    # The top edge is 301pt long. Its two-color 2x6 slice scales to 1/3pt.
    # All 903 copies fit exactly without clipping the first or last stripe.
    tile = Image.new("RGB", (4, 8), "#0d6967")
    tile.paste("#fa6851", (2, 0, 3, 6))
    stream = io.BytesIO()
    tile.save(stream, "PNG")
    encoded = base64.b64encode(stream.getvalue()).decode("ascii")
    css = f"""
        @page {{ size: 303pt 12pt; margin: 0 }}
        * {{ margin: 0; padding: 0 }}
        div {{ box-sizing: border-box; width: 303pt; height: 12pt;
               border: 1pt solid transparent;
               border-image: url(data:image/png;base64,{encoded}) 6 1 1 / 1pt / 0 repeat stretch }}
    """
    engine = fullbleed.PdfEngine()
    html = "<div></div>"
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    page = PdfReader(io.BytesIO(data)).pages[0]
    positions = []

    def collect(operator, operands, matrix, _text_matrix):
        if operator == b"Do":
            positions.append((matrix[4], matrix[4] + matrix[0]))

    page.extract_text(visitor_operand_before=collect)
    assert len(positions) == 903
    for i, (left, right) in enumerate(positions):
        assert left == pytest.approx(1 + i / 3, abs=0.0005)
        assert right == pytest.approx(1 + (i + 1) / 3, abs=0.0005)
