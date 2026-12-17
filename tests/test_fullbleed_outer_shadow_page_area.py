"""Check the saved PDF, including the areas just inside and outside a page margin."""

from importlib.resources import files
from io import BytesIO

import fullbleed
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


def _engine():
    return fullbleed.PdfEngine(
        font_files=[str(files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf"))]
    )


def _pixels(data):
    document = pdfium.PdfDocument(data)
    try:
        for page in document:
            bitmap = page.render(scale=4)
            try:
                yield bitmap.to_pil().convert("RGB")
            finally:
                bitmap.close()
                page.close()
    finally:
        document.close()


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize("blur", [0, 4])
def test_outer_shadow_stops_at_each_pages_own_content_edge(tmp_path, compiled, blur):
    # On the first page the card leaves 12px of room for the shadow. On
    # subsequent pages its right edge coincides with the right page margin.
    html = "<html><body>" + "".join(
        f"<section><div>{word}</div></section>" for word in ("Alpha", "Beta", "Gamma")
    ) + "</body></html>"
    css = """
        @page { size: 180px 140px; margin: 20px 32px 20px 8px; background: #ffd6d6;
                @top-center { content: "Header"; font: 10px Inter } }
        @page :right { margin: 20px 8px 20px 32px }
        @page :first { margin: 20px 8px 20px 20px }
        * { margin: 0 }
        html, body { background: white; font: 14px Inter }
        section { width: 140px; height: 80px; break-before: page }
        div { height: 52px; background: #abccee; border-radius: 6px;
    """ + f"box-shadow: 8px 4px {blur}px #102030, inset 0 0 0 3px #006644 }}"
    engine = _engine()
    raw = engine.compile_pdf(html, css).render_pdf() if compiled else engine.render_pdf(html, css)
    data = bytes(raw)
    (tmp_path / "cards.pdf").write_bytes(data)
    pages = PdfReader(BytesIO(data)).pages
    assert len(pages) == 3
    for page, word in zip(pages, ("Alpha", "Beta", "Gamma"), strict=True):
        text = page.extract_text()
        assert text.count("Header") == text.count(word) == 1

    first, left, right = _pixels(data)
    for image, edge, card_edge in ((first, 172, 160), (left, 148, 148), (right, 172, 172)):
        # At 288 dpi each CSS pixel covers three raster pixels.
        assert image.size == (540, 420)
        margin = image.crop((3 * edge + 1, 3 * 29, 3 * 180, 3 * 70))
        assert margin.getextrema() == ((255, 255), (214, 214), (214, 214))
        assert image.getpixel((3 * (card_edge - 2), 150)) == (0, 102, 68)
    assert max(first.getpixel((3 * 164, 150))) < 80
    for image, x in ((left, 80), (right, 100)):
        assert max(image.getpixel((3 * x, 3 * 74))) < 130


@pytest.mark.parametrize(
    "rule,edge,width",
    [
        ("div { transform: translateX(-12px) }", 148, 8),
        ("section { width: 280px; height: 12px; background: #e38961 }", 90, 4),
    ],
)
def test_shadow_visible_after_translation_or_page_fit(rule, edge, width):
    # Both changes bring the entire shadow inside the page area. Clipping
    # against the original edge in local coordinates would erase it.
    html = "<html><body><div>Alpha</div><section></section></body></html>"
    css = """
        @page { size: 180px 140px; margin: 20px; background: #ffd6d6 }
        * { margin: 0 }
        html, body { background: white; font: 12px Inter }
        div { width: 140px; height: 60px; background: #abccee; box-shadow: 8px 0 0 #102030 }
    """
    image, = _pixels(bytes(_engine().render_pdf(html, css + rule)))
    assert image.getpixel((3 * (edge - 2), 102)) == (171, 204, 238)
    assert image.getpixel((3 * (edge + width // 2), 102)) == (16, 32, 48)
    assert image.getpixel((3 * (edge + width + 2), 102)) == (255, 255, 255)
