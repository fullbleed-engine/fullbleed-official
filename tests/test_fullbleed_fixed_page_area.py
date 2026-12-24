"""Check where fixed boxes actually print, including negative insets into page margins."""

from base64 import b64encode
from importlib.resources import files
from io import BytesIO

import fullbleed
from PIL import Image
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


def _engine():
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    return fullbleed.PdfEngine(font_files=[str(font)])


def _renderings(html, css):
    engine = _engine()
    data = bytes(engine.render_pdf(html, css))
    assert bytes(engine.compile_pdf(html, css).render_pdf()) == data
    previews = engine.render_image_pages(html, css, 144)
    reader = PdfReader(BytesIO(data))
    with pdfium.PdfDocument(data) as document:
        assert len(document) == len(previews) == len(reader.pages)
        for index, preview in enumerate(previews):
            page = document[index]
            bitmap = page.render(scale=2)
            try:
                pdf = bitmap.to_pil().convert("RGB")
            finally:
                bitmap.close()
                page.close()
            native = Image.open(BytesIO(bytes(preview))).convert("RGB")
            assert native.size == pdf.size
            yield reader.pages[index].extract_text(), (native, pdf)


def _check_box(image, rect, color):
    # Both renderers sample at two pixels per point. Check both sides of
    # each edge, away from glyphs and fractional antialiasing.
    x, y, right, bottom = (v * 2 for v in rect)
    for px, py in ((x + 3, bottom - 3), (right - 3, y + 3), (right - 3, bottom - 3)):
        assert image.getpixel((px, py)) == color
    for px, py in (
        (x - 3, bottom - 3),
        (right + 3, bottom - 3),
        (right - 3, y - 3),
        (right - 3, bottom + 3),
    ):
        assert image.getpixel((px, py)) != color


@pytest.mark.parametrize("nested", [False, True])
def test_fixed_bands_repeat_in_asymmetric_page_margins(nested):
    body = "<header>ROUTE</header><footer>FILE</footer>" + "".join(
        f"<section>{word}</section>" for word in ("First", "Second", "Third")
    )
    if nested:
        body = f"<article>{body}</article>"
    css = """
        @page {size: 300pt 240pt; margin: 36pt 40pt 28pt 20pt; background: #f6f2e8}
        @page :first {margin: 40pt 32pt 32pt 28pt}
        @page :right {margin: 32pt 20pt 24pt 40pt}
        * {margin: 0; padding: 0; box-sizing: border-box}
        body {font: 10pt/14pt Inter}
        article {position: relative; margin-left: 14pt}
        header, footer {position: fixed; height: 16pt; color: white}
        header {top: -24pt; left: 0; right: 0; background: #154e40; z-index: 3}
        footer {bottom: -20pt; right: 10%; width: 25%; background: #9f4206; z-index: -1}
        section {height: 90pt; background: #c7dbe3; break-before: page}
    """
    # Each page area is 240pt wide. A 25% footer with a 10% right
    # inset starts 156pt from its left edge and is exactly 60pt wide.
    expected = [("First", 28, 40, 208), ("Second", 20, 36, 212), ("Third", 40, 32, 216)]
    for (text, images), (word, left, top, bottom) in zip(_renderings(body, css), expected, strict=True):
        assert word in text and text.count("ROUTE") == text.count("FILE") == 1
        for image in images:
            assert image.size == (600, 480)
            header = (left, top - 24, left + 240, top - 8)
            footer = (left + 156, bottom + 4, left + 216, bottom + 20)
            _check_box(image, header, (21, 78, 64))
            _check_box(image, footer, (159, 66, 6))
            for rect in (header, footer):
                band = image.crop(tuple(v * 2 for v in rect))
                assert sum(band.convert("L").histogram()[250:]) > 10
            # A full-width fixed band must not trigger page-wide shrink.
            assert image.getpixel(((left + 236) * 2, (top + 86) * 2)) == (199, 219, 227)


@pytest.mark.parametrize("position", ["absolute", "fixed"])
def test_positioned_panel_contains_its_block_logo_margin(position):
    marker = BytesIO()
    Image.new("RGB", (8, 8), "#006244").save(marker, format="PNG")
    png = b64encode(marker.getvalue()).decode("ascii")
    html = f'<section><img alt="" src="data:image/png;base64,{png}"></section>'
    css = f"""
        @page {{size: 120pt 120pt; margin: 0}}
        html, body {{margin: 0}}
        section {{position: {position}; left: 10pt; top: 15pt;
                  width: 80pt; height: 60pt; background: #c7dbe3}}
        img {{display: block; margin: 10pt 20pt; width: 40pt; height: 40pt}}
    """
    [(_, images)] = list(_renderings(html, css))
    for image in images:
        _check_box(image, (10, 15, 90, 75), (199, 219, 227))
        _check_box(image, (30, 25, 70, 65), (0, 98, 68))


@pytest.mark.parametrize("inside_header", [False, True])
def test_fixed_logo_uses_percentage_width_once(inside_header):
    marker = BytesIO()
    Image.new("RGB", (30, 8), "#006244").save(marker, format="PNG")
    png = b64encode(marker.getvalue()).decode("ascii")
    image = f'<img alt="" src="data:image/png;base64,{png}">'
    css = """
        @page {size: 300pt 210pt; margin: 36pt 40pt 30pt 20pt}
        * {margin: 0; padding: 0; box-sizing: border-box}
        img {width: 25%; height: 16pt}
    """
    if inside_header:
        # Adjacent inline logos must also advance by their measured width.
        body = f"<header>{image}{image}</header>"
        css += "header {position: fixed; top: -24pt; left: 0; right: 0; height: 16pt}"
        rect = (20, 12, 140, 28)
    else:
        body = image
        css += "img {position: fixed; top: -24pt; right: 10%}"
        rect = (176, 12, 236, 28)
    [(_, images)] = _renderings(body + "<main>Road</main>", css)
    for rendering in images:
        _check_box(rendering, rect, (0, 98, 68))
        if inside_header:
            assert rendering.getpixel((154, 40)) == (0, 98, 68)
            assert rendering.getpixel((166, 40)) == (0, 98, 68)


def test_fixed_percentages_follow_the_selected_named_page():
    css = """
        @page {size: 300pt 220pt; margin: 20pt}
        @page wide {size: 380pt 240pt; margin: 30pt 60pt 50pt 40pt}
        * {margin: 0; padding: 0}
        section {page: wide; height: 30pt}
        aside {position: fixed; right: 10%; bottom: 25%;
               width: calc(50% - 10pt); height: 25%; background: #154e40}
    """
    [(text, images)] = _renderings("<aside></aside><section>Wide</section>", css)
    assert "Wide" in text
    for image in images:
        assert image.size == (760, 480)
        # Content area (40,30) to (320,190), 280pt by 160pt.
        _check_box(image, (162, 110, 292, 150), (21, 78, 64))


def test_fixed_zero_margins_and_absolute_ancestor_keep_their_own_origins():
    css = """
        @page {size: 220pt 180pt; margin: 0}
        * {margin: 0; padding: 0}
        article {position: relative; margin: 30pt 40pt; height: 80pt}
        header, aside {top: 10pt; left: 12pt; width: 32pt; height: 16pt}
        header {position: fixed; background: #154e40}
        aside {position: absolute; background: #9f4206}
    """
    [(_, images)] = _renderings("<article><header></header><aside></aside></article>", css)
    for image in images:
        _check_box(image, (12, 10, 44, 26), (21, 78, 64))
        _check_box(image, (52, 40, 84, 56), (159, 66, 6))
