"""Check separate and collapsed cell paint in the actual PDF."""

import fullbleed
import pypdfium2 as pdfium
import pytest


WHITE = (255, 255, 255)
FILL = (144, 202, 249)
INK = (1, 87, 155)


def _cell(style, *, tag="td", collapse="separate", compiled=False, content=""):
    html = f"<html><body><table><tr><{tag}>{content}</{tag}></tr></table></body></html>"
    css = f"""
        @page {{ size: 160px 120px; margin: 0; }}
        * {{ box-sizing: border-box; padding: 0; margin: 0; }}
        html, body {{ background: white; }}
        body {{ padding: 20px; }}
        table {{ border-spacing: 0; border-collapse: {collapse}; }}
        th, td {{ width: 120px; height: 80px; background: #90caf9; {style} }}
        div {{ width: 100px; height: 60px; background: #01579b; }}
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
@pytest.mark.parametrize("tag", ["th", "td"])
def test_elliptical_cell_border_matches_the_fill(tag, compiled):
    image = _cell("border: 6px solid #01579b; border-radius: 50%;", tag=tag, compiled=compiled)
    assert image.getpixel((28, 28)) == WHITE
    assert image.getpixel((80, 22)) == INK
    assert image.getpixel((22, 60)) == INK
    assert image.getpixel((80, 60)) == FILL
    assert image.getpixel((132, 92)) == WHITE


def test_inset_shadow_starts_at_cell_padding_edge():
    image = _cell("border: 8px solid transparent; border-radius: 24px;"
                  "box-shadow: inset 0 0 0 8px #01579b;")
    assert image.getpixel((24, 24)) == WHITE
    assert image.getpixel((80, 24)) == FILL
    assert image.getpixel((80, 31)) == INK
    assert image.getpixel((80, 40)) == FILL


def test_rounded_cell_clips_overflow_at_inner_curve():
    image = _cell("overflow: hidden; border-radius: 45px 0 0 0; vertical-align: top;",
                  content="<div></div>")
    assert image.getpixel((24, 24)) == WHITE
    assert image.getpixel((70, 30)) == INK
    assert image.getpixel((136, 24)) == FILL


def test_collapsed_cell_keeps_square_corners():
    rounded = _cell("border-radius: 50%;", collapse="collapse")
    square = _cell("border-radius: 0;", collapse="collapse")
    assert rounded.getpixel((24, 24)) == FILL
    assert rounded.tobytes() == square.tobytes()
