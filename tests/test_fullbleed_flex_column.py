"""A percentage basis in an auto-height flex column sizes to content (#274)."""

from io import BytesIO

import fullbleed
from PIL import Image
import pypdfium2 as pdfium
import pytest


@pytest.mark.parametrize(
    "flex, card, expected_height",
    [
        ("1", "min-height:200px", 404),
        ("1 1 0%", "min-height:200px", 404),
        ("1 1 25%", "", 404),
        ("1 1 calc(10% + 8px)", "flex-wrap:wrap", 404),
        ("1 1 content", "min-height:200px", 404),
        ("1 1 0px", "min-height:200px", 204),
        ("1 1 0", "min-height:200px", 204),
        ("1", "min-height:480px", 484),
        ("1", "height:200px", 204),
    ],
)
def test_column_flex_basis_in_pdf_and_preview(flex, card, expected_height):
    rows = "".join(f'<div class="row">row {i}</div>' for i in range(1, 7))
    html = f"""
        <div class="card">
            <div class="fill"><div class="scroll">{rows}</div></div>
            <div class="footer">footer</div>
        </div>
    """
    css = f"""
        @page {{ size:400px 600px; margin:0 }}
        body {{ margin:20px; font:16px/18px sans-serif }}
        .card, .fill {{ display:flex; flex-direction:column }}
        .card {{ border:2px solid #333; width:300px; {card} }}
        .fill, .scroll {{ flex:{flex} }}
        .scroll {{ overflow:auto }}
        .row {{ height:60px; border-bottom:1px solid #999; background:#cde }}
        .footer {{ padding:8px; background:#fdb }}
    """

    def check(image):
        # Sample away from the text at 96 dpi. Text extraction alone also
        # finds the rows hidden by the overflow clip in the original bug.
        assert image.size == (400, 600)
        bottom = 20 + expected_height
        assert image.getpixel((21, bottom - 1))[:3] == (51, 51, 51)
        assert image.getpixel((21, bottom + 1))[:3] != (51, 51, 51)
        if expected_height >= 404:
            for i in range(6):
                assert image.getpixel((224, 52 + i * 61))[:3] == (204, 221, 238)
            assert image.getpixel((224, bottom - 12))[:3] == (255, 221, 187)

    engine = fullbleed.PdfEngine()
    preview, = engine.render_image_pages(html, css, 96)
    with Image.open(BytesIO(preview)) as image:
        check(image)
    with pdfium.PdfDocument(bytes(engine.render_pdf(html, css))) as pdf:
        assert len(pdf) == 1
        check(pdf[0].render(scale=96 / 72).to_pil())


@pytest.mark.parametrize(
    "basis, column, footer_y",
    [
        ("0%", "", 120),
        ("50%", "", 120),
        ("content", "", 120),
        ("auto", "", 50),
        ("0px", "", 0),
        ("50%", "height:160px", 80),
    ],
)
def test_column_basis_and_explicit_item_height(basis, column, footer_y):
    html = """
        <div class="column">
            <div class="item"><div class="content"></div></div>
            <div class="footer"></div>
        </div>
    """
    css = f"""
        @page {{ size:200px 180px; margin:0 }}
        body {{ margin:0 }}
        .column {{ display:flex; flex-direction:column; {column} }}
        .item {{ position:relative; height:50px; flex:0 0 {basis}; overflow:hidden }}
        .content {{ height:120px; background:#cde }}
        .footer {{ height:20px; background:#fdb }}
    """

    def check(image):
        assert image.getpixel((10, footer_y + 5))[:3] == (255, 221, 187)
        if footer_y:
            assert image.getpixel((10, footer_y - 5))[:3] == (204, 221, 238)
        assert image.getpixel((10, footer_y + 25))[:3] != (204, 221, 238)

    engine = fullbleed.PdfEngine()
    preview, = engine.render_image_pages(html, css, 96)
    with Image.open(BytesIO(preview)) as image:
        check(image)
    with pdfium.PdfDocument(bytes(engine.render_pdf(html, css))) as pdf:
        assert len(pdf) == 1
        check(pdf[0].render(scale=96 / 72).to_pil())
