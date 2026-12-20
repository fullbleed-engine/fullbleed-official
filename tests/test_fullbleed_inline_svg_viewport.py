"""Check inline SVG viewport layout against the independently rasterized PDF."""

from contextlib import closing

import fullbleed
import pypdfium2 as pdfium
import pytest


BLUE = (0, 122, 200)
WHITE = (255, 255, 255)
RED = (255, 0, 0)


def render(attrs, dimensions, *, form=False, compiled=False):
    html = f"""
        <div>
          <svg {attrs} viewBox="0 0 250 100">
            <rect width="250" height="100" fill="#007ac8"/>
          </svg>
          <div class="end"></div>
        </div>
    """
    css = f"""
        @page {{ size: 400pt 300pt; margin: 0 }}
        body {{ margin: 0 }}
        div {{ width: 350pt }}
        svg {{ display: block; {dimensions} }}
        .end {{ background: red; height: 4pt }}
    """
    engine = fullbleed.PdfEngine(svg_form_xobjects=form)
    if compiled:
        pdf = engine.compile_pdf(html, css).render_pdf()
    else:
        pdf = engine.render_pdf(html, css)
    with pdfium.PdfDocument(bytes(pdf)) as doc:
        assert len(doc) == 1
        with closing(doc[0]) as page, closing(page.render(scale=1)) as bitmap:
            return bitmap.to_pil().convert("RGB")


@pytest.mark.parametrize(
    ("attrs", "css", "width", "height"),
    [
        ("", "width: 100%; height: 140pt", 350, 140),
        ("", "width: 100%; height: auto", 350, 140),
        ("", "width: 50%; height: 70pt", 175, 70),
        ('width="100%" height="140pt"', "", 350, 140),
        ('width="120" height="48"', "width: 100%; height: auto", 350, 140),
        ('width="120" height="48"', "width: 350pt; height: 140pt", 350, 140),
        ('width="120" height="48"', "", 90, 36),
        ('width="2.5in" height="1in"', "", 180, 72),
        ("", "width:0; min-width:175pt; height:70pt", 175, 70),
        ('style="width:100%"', "max-width:250pt", 250, 100),
        ('style="width:80pt"', "width:50% !important", 175, 70),
    ],
)
def test_svg_used_size_and_following_content(attrs, css, width, height):
    page = render(attrs, css)
    assert page.getpixel((2, 2)) == BLUE
    assert page.getpixel((width - 2, height - 2)) == BLUE
    assert page.getpixel((width + 2, height // 2)) == WHITE
    assert page.getpixel((10, height + 2)) == RED
    assert page.getpixel((10, height + 6)) == WHITE


@pytest.mark.parametrize("form", [False, True])
@pytest.mark.parametrize("compiled", [False, True])
def test_svg_meet_centers_in_the_final_viewport_and_applies_opacity_once(
    form, compiled
):
    # 250:100 fitted into 350 x 70 paints 175 x 70 at x=87.5.
    page = render(
        'opacity="0.5"', "width:100%; height:70pt", form=form, compiled=compiled
    )
    for x in (85, 265):
        assert page.getpixel((x, 35)) == WHITE
    for x in (90, 260):
        assert page.getpixel((x, 35)) == pytest.approx((128, 189, 228), abs=2)
    assert page.getpixel((10, 72)) == RED


def test_svg_none_maps_the_viewbox_to_both_used_axes():
    page = render('preserveAspectRatio="none"', "width:100%; height:70pt")
    assert page.getpixel((1, 1)) == page.getpixel((348, 68)) == BLUE


@pytest.mark.parametrize(
    ("attrs", "css", "following_y"),
    [
        ('width="0" height="0"', "", 0),
        ("", "width:0; height:70pt", 70),
        ("", "width:100%; max-width:0; height:70pt", 70),
        ("", "width:100%; height:0", 0),
    ],
)
def test_zero_viewport_suppresses_paint_without_hiding_the_next_row(
    attrs, css, following_y
):
    page = render(attrs, css)
    assert all(
        color != BLUE
        for count, color in page.getcolors(maxcolors=page.width * page.height)
    )
    assert page.getpixel((10, following_y + 2)) == RED
