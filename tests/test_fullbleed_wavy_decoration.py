"""The end of a wavy underline must not turn into a tall spike."""

import io
import math

import fullbleed
import pypdfium2 as pdfium
import pytest
from PIL import Image, ImageChops


def _render(html, css):
    engine = fullbleed.PdfEngine()
    pdf = bytes(engine.render_pdf(html, css))
    assert pdf == bytes(engine.compile_pdf(html, css).render_pdf())
    preview = Image.open(io.BytesIO(bytes(engine.render_image_pages(html, css, 288)[0]))).convert("RGB")
    with pdfium.PdfDocument(pdf) as doc:
        page = doc[0]
        bitmap = page.render(scale=4)
        try:
            printed = bitmap.to_pil().convert("RGB")
        finally:
            bitmap.close()
            page.close()
    return preview, printed


def _red_ink(image):
    r, g, _ = image.split()
    return ImageChops.subtract(r, g).point(lambda value: 255 if value > 80 else 0).getbbox()


@pytest.mark.parametrize("count", [1, 2, 3, 4])
def test_wavy_underline_ends_inside_the_text_span_and_respects_offset(count):
    # Courier advances 13.2 pt per X. A 4 pt stroke has 12 pt half-waves,
    # leaving a short final arc in each direction as the line grows.
    html = "<span>" + "X" * count + "</span>"
    css = """
        @page { size: 160pt 90pt; margin: 0 }
        body { margin: 0; padding: 12pt; font: 22pt/36pt Courier; color: #111 }
        span { text-decoration: underline wavy #d7263d; text-decoration-skip-ink: none;
               text-decoration-thickness: 4pt; text-underline-offset: 6pt }
    """
    for image in _render(html, css):
        left, top, right, bottom = _red_ink(image)
        # The baseline is 36 pt. The near edge starts at 42 pt and a
        # 3.75 pt excursion plus the stroke puts the far edge at 53.5 pt.
        assert abs(top - 42 * 4) <= 1
        assert bottom <= 53.5 * 4 + 1
        assert abs(left - 12 * 4) <= 1
        assert abs(right - math.ceil((12 + 13.2 * count) * 4)) <= 1


def test_auto_wavy_underline_clears_flat_bottomed_glyphs():
    css = """
        @page { size: 160pt 90pt; margin: 0 }
        body { margin: 0; padding: 12pt; font: 34pt/44pt Helvetica; color: #111 }
        span { text-decoration: underline wavy #d7263d; text-decoration-skip-ink: none;
               text-decoration-thickness: 3pt }
    """
    for image in _render("<span>Wave</span>", css):
        # A clear gap remains even with ink skipping disabled.
        glyphs = image.getchannel("R").point(lambda r: 255 if r < 100 else 0).getbbox()
        assert glyphs[3] < _red_ink(image)[1]
