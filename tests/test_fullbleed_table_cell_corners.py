"""Check separate and collapsed cell paint in the actual PDF."""

import fullbleed
import pypdfium2 as pdfium
import pytest


WHITE = (255, 255, 255)
FILL = (144, 202, 249)
INK = (1, 87, 155)


def _cell(style, *, tag="td", collapse="separate", compiled=False, content=""):
    cell = f"<{tag}>{content}</{tag}>"
    markup = f"<section>{cell}</section>" if tag == "span" else f"<table><tr>{cell}</tr></table>"
    html = f"<html><body>{markup}</body></html>"
    css = f"""
        @page {{ size: 160px 120px; margin: 0; }}
        * {{ box-sizing: border-box; padding: 0; margin: 0; }}
        html, body {{ background: white; }}
        body {{ padding: 20px; }}
        table {{ border-spacing: 0; border-collapse: {collapse}; }}
        span {{ display: table-cell; }}
        th, td, span {{ width: 120px; height: 80px; background: #90caf9; {style} }}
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


@pytest.mark.parametrize("tag,compiled", [("td", False), ("th", True)])
@pytest.mark.parametrize("collapse", ["separate", "collapse"])
def test_cell_shadow_stack_preserves_order_and_border_model(tag, compiled, collapse):
    image = _cell(
        "box-shadow: 8px 0 #01579b, inset 0 8px #01579b, "
        "inset 0 0 0 14px #e84a20, 14px 0 #e84a20;",
        tag=tag,
        compiled=compiled,
        collapse=collapse,
    )
    # The first shadow of each kind paints on top. Inset shadows survive
    # border collapse, whereas an outer shadow belongs only to separate cells.
    orange = (232, 74, 32)
    assert image.getpixel((80, 24)) == INK
    assert image.getpixel((80, 31)) == orange
    assert image.getpixel((80, 60)) == FILL
    assert image.getpixel((144, 60)) == (INK if collapse == "separate" else WHITE)
    assert image.getpixel((151, 60)) == (orange if collapse == "separate" else WHITE)


def test_cell_outer_shadow_knocks_out_transparent_rounded_box():
    image = _cell("background: transparent; border-radius: 24px; box-shadow: 12px 0 #01579b;")
    assert image.getpixel((80, 60)) == WHITE
    assert image.getpixel((144, 60)) == INK
    assert image.getpixel((149, 22)) == WHITE


def test_rear_blurred_inset_uses_the_cell_padding_edge():
    common = "border: 8px solid transparent; border-radius: 24px;"
    rear = "inset 0 0 8px 8px #01579b"
    single = _cell(common + "box-shadow: " + rear)
    layered = _cell(common + "box-shadow: inset 0 4px #e84a20, " + rear)
    assert layered.getpixel((80, 24)) == FILL
    assert layered.getpixel((80, 30)) == (232, 74, 32)
    assert single.getpixel((80, 88)) != FILL
    assert layered.getpixel((80, 88)) == single.getpixel((80, 88))


def test_anonymous_table_cell_keeps_second_inset():
    image = _cell("box-shadow: inset 8px 0 #01579b, inset -8px 0 #e84a20;", tag="span")
    assert image.getpixel((24, 60)) == INK
    assert image.getpixel((80, 60)) == FILL
    assert image.getpixel((136, 60)) == (232, 74, 32)
