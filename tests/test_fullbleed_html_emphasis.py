"""Inspect saved PDFs from an installed wheel, including embedded font selection."""
from hashlib import sha256
from importlib.resources import files
from io import BytesIO
from pathlib import Path

import fullbleed
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


_CSS = """
    @page { size: 240pt 130pt; margin: 12pt }
    * { margin: 0; padding: 0 }
    body { font: 14pt/22pt "Noto Sans" }
"""


def _regular():
    path = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    return fullbleed.PdfEngine(font_files=[str(path)])


def _render(engine, html, css="", *, slanted):
    styles = _CSS + css
    pdf = bytes(engine.render_pdf(html, styles))
    assert bytes(engine.compile_pdf(html, styles).render_pdf()) == pdf
    (page,) = PdfReader(BytesIO(pdf)).pages
    assert "Field notes" in page.extract_text()
    # Keeping a styled run can change line metrics even with synthesis off.
    # Inspect the text matrices directly instead of inferring slant from width.
    shears = [float(args[2]) for args, op in page.get_contents().operations if op == b"Tm"]
    assert any(shears) == slanted
    with pdfium.PdfDocument(pdf) as doc:
        rendered = doc[0]
        bitmap = rendered.render(scale=2)
        try:
            pixels = bitmap.to_pil().convert("RGB").tobytes()
        finally:
            bitmap.close()
            rendered.close()
    (preview,) = engine.render_image_pages(html, styles, 144)
    return sha256(pixels).digest(), sha256(bytes(preview)).digest()


@pytest.mark.parametrize("tag", ["cite", "dfn", "em", "i", "var", "address"])
def test_default_italics_and_author_reset(tag):
    engine = _regular()
    run = f"<{tag}>Field notes</{tag}>"
    html = run if tag == "address" else f"<p>See {run} here.</p>"
    italic = _render(engine, html, f"{tag} {{ font-style: italic }}", slanted=True)
    upright = _render(engine, html, f"{tag} {{ font-style: normal }}", slanted=False)
    assert all(a != b for a, b in zip(italic, upright))
    assert _render(engine, html, slanted=True) == italic
    disabled = _render(engine, html, "body { font-synthesis-style: none }", slanted=False)
    assert all(a != b for a, b in zip(italic, disabled))


def test_nested_emphasis_uses_a_registered_italic_even_when_synthesis_is_off():
    fonts = Path(__file__).resolve().parents[1] / "examples/design_showcase/fonts"
    engine = fullbleed.PdfEngine(
        font_files=[str(fonts / f"DMSerifDisplay-{face}.ttf") for face in ("Regular", "Italic")]
    )
    css = _CSS + "body { font-family: 'DM Serif Display'; font-synthesis: none }"
    html = "<p>Entry <em><span>Field notes</span></em> ends.</p>"
    pdf = bytes(engine.render_pdf(html, css))
    control = html.replace("<em>", "<span style='font-style: italic'>").replace("</em>", "</span>")
    assert pdf == bytes(engine.render_pdf(control, css))
    (page,) = PdfReader(BytesIO(pdf)).pages
    assert "Entry Field notes ends." in page.extract_text()
    faces = {str(font.get_object()["/BaseFont"]) for font in page["/Resources"]["/Font"].values()}
    assert any("DMSerifDisplay-Italic" in face for face in faces), faces
    assert any("DMSerifDisplay-Regular" in face for face in faces), faces
