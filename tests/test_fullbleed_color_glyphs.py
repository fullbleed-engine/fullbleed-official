"""Check original searchable text and vector colors in three render paths."""
from io import BytesIO
from pathlib import Path

import pytest

import fullbleed

BARS = Path(__file__).parent / "fixtures/color-glyph/FullbleedBars-Regular.ttf"
CSS = 'body { font: 60pt "Fullbleed Bars"; margin: 0 }'
HTML = "<p>AAB</p>"


def _check_bars(image):
    # At 72 dpi each glyph advances 60 pixels, with 18 pixels of paint
    # on each side. The second layer in A is translucent, B is opaque.
    image = image.convert("RGB")
    from PIL import Image, ImageChops

    box = ImageChops.difference(image, Image.new("RGB", image.size, "white")).getbbox()
    assert box
    x, y, right, bottom = box
    assert right - x == pytest.approx(168, abs=2)
    assert bottom - y == pytest.approx(42, abs=2)
    red, blue, tint = (255, 0, 0), (0, 0, 255), (128, 128, 255)
    for i, color in enumerate([red, tint, red, tint, blue, red]):
        actual = image.getpixel((x + 9 + 30 * i, (y + bottom) // 2))
        assert actual == pytest.approx(color, abs=2)


@pytest.mark.parametrize("shape", [True, False])
def test_static_color_glyphs_share_paths_preserve_text_and_match_previews(tmp_path, shape):
    pdfium = pytest.importorskip("pypdfium2")
    pypdf = pytest.importorskip("pypdf")
    image = pytest.importorskip("PIL.Image")
    engine = fullbleed.PdfEngine(font_files=[str(BARS)], shape_text=shape)
    pdf = bytes(engine.render_pdf(HTML, CSS))
    assert pdf.count(b"/Subtype /Form") == 2
    assert b"+FullbleedBars-Regular" in pdf
    reader = pypdf.PdfReader(BytesIO(pdf))
    assert reader.pages[0].extract_text().strip() == "AAB"
    with pdfium.PdfDocument(pdf) as doc:
        _check_bars(doc[0].render(scale=1).to_pil())
    native, = engine.render_image_pages(HTML, CSS, 72)
    path = tmp_path / "bars.pdf"
    path.write_bytes(pdf)
    finalized, = engine.render_finalized_pdf_image_pages(str(path), 72)
    for png in (native, finalized):
        with image.open(BytesIO(bytes(png))) as preview:
            _check_bars(preview)
    assert pdf == bytes(engine.render_pdf(HTML, CSS))


def test_unsupported_color_glyph_keeps_complete_font_without_partial_paint():
    pypdf = pytest.importorskip("pypdf")
    engine = fullbleed.PdfEngine(font_files=[str(BARS)])
    pdf = bytes(engine.render_pdf("<p>AX</p>", CSS))
    assert pdf.count(b"/Subtype /Form") == 1
    page = pypdf.PdfReader(BytesIO(pdf)).pages[0]
    assert page.extract_text().strip() == "AX"
    fonts = page["/Resources"]["/Font"]
    font, = [f.get_object() for f in fonts.values() if f.get_object()["/Subtype"] == "/Type0"]
    descendant = font["/DescendantFonts"][0].get_object()
    assert descendant["/FontDescriptor"]["/FontFile2"].get_data() == BARS.read_bytes()


def test_color_glyph_masks_apply_once_across_overlapping_layers(tmp_path):
    pdfium = pytest.importorskip("pypdfium2")
    image = pytest.importorskip("PIL.Image")
    from PIL import ImageChops

    engine = fullbleed.PdfEngine(font_files=[str(BARS)])
    html = "<p>D</p>"
    pdf = bytes(engine.render_pdf(html, CSS))
    path = tmp_path / "mask.pdf"
    path.write_bytes(pdf)

    def check(frame):
        im = frame.convert("RGB")
        x, y, right, bottom = ImageChops.difference(im, image.new("RGB", im.size, "white")).getbbox()
        assert right - x == pytest.approx(30, abs=2)
        assert bottom - y == pytest.approx(42, abs=2)
        for dx in (4, 15, 25):
            assert im.getpixel((x + dx, (bottom + y) // 2)) == pytest.approx((128, 128, 255), abs=2)

    with pdfium.PdfDocument(pdf) as doc:
        check(doc[0].render(scale=1).to_pil())
    direct, = engine.render_image_pages(html, CSS, 72)
    finalized, = engine.render_finalized_pdf_image_pages(str(path), 72)
    for png in (direct, finalized):
        with image.open(BytesIO(bytes(png))) as frame:
            check(frame)
