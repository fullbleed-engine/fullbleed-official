"""A vertical page cut must not change horizontal filter coverage."""

from io import BytesIO

import fullbleed
from pypdf import PdfReader
import pytest


def _edge_rows(engine, style, height):
    html = "<html><body><section><div></div><div></div></section></body></html>"
    css = f"""
        @page {{ size: 120px {height}px; margin: 0 }}
        * {{ margin: 0; box-sizing: border-box }}
        section {{ width: 87px; margin-left: 15px;
                   filter: contrast(1.1) drop-shadow(2px 1px 0 #90a4ae);
                   {style} }}
        div {{ height: 52px }}
    """
    direct = bytes(engine.render_pdf(html, css))
    assert direct == bytes(engine.compile_pdf(html, css).render_pdf())
    rows = []
    for page in PdfReader(BytesIO(direct)).pages:
        # Page resources may include other pages' images. Read the one painted
        # here, including its soft mask, away from the actual horizontal cut.
        [name] = [
            str(args[0]) for args, op in page.get_contents().operations if op == b"Do"
        ]
        image = page.images[name].image.convert("RGBA")
        y = image.height // 2
        rows.append(image.crop((0, y, image.width, y + 1)).tobytes())
    return rows


@pytest.mark.parametrize(
    "style",
    [
        "background: #e7f5ff",
        "border: 2px solid #577590",
        "background: #e7f5ff; border: 2px solid #577590",
        "background: #e7f5ff; border: 2px solid #577590; box-decoration-break: clone",
    ],
    ids=["fill", "border", "both", "clone"],
)
def test_fragmented_filter_preserves_fractional_inline_edges(style):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    engine = fullbleed.PdfEngine()
    [whole] = _edge_rows(engine, style, 144)
    # The width and left margin give fractional coverage on both sides.
    assert any(0 < alpha < 255 for alpha in whole[3::4])
    assert _edge_rows(engine, style, 80) == [whole, whole]
