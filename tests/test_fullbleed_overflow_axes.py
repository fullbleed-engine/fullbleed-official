"""Check the printed edges of mixed-axis overflow after the cascade."""

import fullbleed
import pypdfium2 as pdfium
import pytest


WHITE = (255, 255, 255)
GREEN = (10, 127, 46)


def _paint(declarations, *, compiled=False):
    html = '<div class="frame"><div class="ink"></div></div>'
    css = f"""
        @page {{ size: 160px 160px; margin: 0; }}
        * {{ box-sizing: border-box; padding: 0; margin: 0; }}
        body {{ padding: 20px; background: white; }}
        .frame {{ width: 80px; height: 80px; {declarations} }}
        .ink {{ width: 120px; height: 120px; background: #0a7f2e; }}
    """
    engine = fullbleed.PdfEngine()
    data = engine.compile_pdf(html, css).render_pdf() if compiled else engine.render_pdf(html, css)
    with pdfium.PdfDocument(bytes(data)) as doc:
        assert len(doc) == 1
        page = doc[0]
        try:
            bitmap = page.render(scale=96 / 72)
            try:
                return bitmap.to_pil().convert("RGB")
            finally:
                bitmap.close()
        finally:
            page.close()


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize("declarations", [
    "overflow-x: visible; overflow-y: hidden;",
    "overflow-x: hidden;",
    "overflow: auto visible;",
    "overflow: visible scroll;",
    "overflow: hidden clip; overflow-clip-margin: 20px;",
    "overflow: clip auto; overflow-clip-margin: 20px;",
])
def test_scrollable_axis_clips_both_edges_at_the_padding_box(declarations, compiled):
    image = _paint(declarations, compiled=compiled)
    assert image.getpixel((90, 90)) == GREEN
    assert image.getpixel((110, 60)) == WHITE
    assert image.getpixel((60, 110)) == WHITE


@pytest.mark.parametrize("declarations, right, bottom", [
    ("overflow: clip visible;", WHITE, GREEN),
    ("overflow: visible clip;", GREEN, WHITE),
    ("overflow: clip; overflow-clip-margin: 20px;", GREEN, GREEN),
    ("overflow: hidden visible; overflow-x: visible;", GREEN, GREEN),
])
def test_non_scrollable_axes_keep_their_own_edges(declarations, right, bottom):
    image = _paint(declarations)
    assert image.getpixel((90, 90)) == GREEN
    assert image.getpixel((110, 60)) == right
    assert image.getpixel((60, 110)) == bottom
