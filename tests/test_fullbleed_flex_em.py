"""Regression tests for font-relative main sizes on flex items (#251)."""

from io import BytesIO

import fullbleed
from PIL import Image
import pypdfium2 as pdfium
import pytest


@pytest.mark.parametrize(
    "row, icon, width, height, gap",
    [
        ("", "", 40, 40, 0),
        ("display:inline-flex", "font-size:1.25rem", 20, 20, 0),
        ("gap:1em", "display:flex", 40, 40, 16),
        ("flex-wrap:wrap", "width:11px;flex-basis:1em", 40, 40, 0),
        ("", "width:calc(1em + 10%)", 66, 40, 0),
        ("", "width:clamp(12px, 1em + 10%, 63px)", 63, 40, 0),
        ("", "width:1rem", 16, 40, 0),
        ("flex-direction:column", "", 40, 40, 0),
        ("flex-direction:column", "height:10px;flex-basis:1em", 40, 40, 0),
    ],
)
def test_flex_main_size_uses_item_font_in_pdf_and_preview(row, icon, width, height, gap):
    engine = fullbleed.PdfEngine()
    html = '<div class="row"><span class="icon"></span><span>label</span></div>'
    css = f"""
        @page {{ size:300px 200px; margin:0 }}
        body {{ margin:20px; font:16px/1 sans-serif }}
        .row {{ display:flex; align-items:flex-start; {row} }}
        .icon {{ width:1em; height:1em; font-size:40px; background:#36c; flex-shrink:0; {icon} }}
    """

    def check_box(image):
        # At 96 dpi the page is 300 by 200 pixels, with 260px available to the row.
        blue = (51, 102, 204)
        assert image.size == (300, 200)
        assert image.getpixel((20, 20))[:3] == blue
        assert image.getpixel((19 + width, 19 + height))[:3] == blue
        assert image.getpixel((20 + width, 20))[:3] != blue
        assert image.getpixel((20, 20 + height))[:3] != blue

    preview, = engine.render_image_pages(html, css, 96)
    with Image.open(BytesIO(preview)) as image:
        check_box(image)
    with pdfium.PdfDocument(bytes(engine.render_pdf(html, css))) as pdf:
        assert len(pdf) == 1
        page = pdf[0]
        check_box(page.render(scale=96 / 72).to_pil())
        if "column" not in row:
            # Check the reserved space too. An overflowing icon can paint at
            # full width while the following text still starts too early.
            text = page.get_textpage()
            index, _ = text.search("label").get_next()
            left = text.get_charbox(index)[0] * 96 / 72
            assert left == pytest.approx(20 + width + gap, abs=2)
