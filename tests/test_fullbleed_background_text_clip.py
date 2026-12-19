"""A clipped background follows shaped glyphs and leaves one searchable run."""

from importlib.resources import files
from io import BytesIO

import fullbleed
import pypdfium2 as pdfium
import pytest
from PIL import Image, ImageChops
from pypdf import PdfReader


CSS = """
@page { size: 300px 140px; margin: 0 }
* { margin: 0; padding: 0 }
body { font: 56px/65px Sample }
div { width: 280px; height: 130px; text-align: center }
"""
GRADIENT = "background-image:linear-gradient(to right,#cc0000,#0044dd);"
WORD = "<div>BOOK</div>"


@pytest.fixture(scope="module")
def engine():
    engine = fullbleed.PdfEngine()
    bundle = fullbleed.AssetBundle()
    font = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle.add_file(str(font), fullbleed.AssetKind.Font, name="Sample")
    engine.register_bundle(bundle)
    return engine


def render(engine, rule, html=WORD, extra=""):
    css = CSS + "div {" + rule + "}" + extra
    data = bytes(engine.render_pdf(html, css))
    assert bytes(engine.compile_pdf(html, css).render_pdf()) == data
    page = PdfReader(BytesIO(data)).pages[0]
    assert not page.images
    with pdfium.PdfDocument(data) as doc:
        sheet = doc[0]
        bitmap = sheet.render(scale=2)
        try:
            pdf = bitmap.to_pil().convert("RGB").copy()
        finally:
            bitmap.close()
            sheet.close()
    native = Image.open(BytesIO(bytes(engine.render_image_pages(html, css, 144)[0]))).convert("RGB")
    return page.extract_text().strip(), [pdf, native]


def ink(image):
    # Compare the interior to a plain text control, allowing antialiasing at the edges.
    r, g, b = image.split()
    darkest = ImageChops.darker(ImageChops.darker(r, g), b)
    return darkest.point(lambda v: 255 if v < 160 else 0)


def assert_similar_ink(clipped, control):
    a, b = ink(clipped), ink(control)
    count = b.histogram()[255]
    assert count > 1200
    diff = ImageChops.difference(a, b)
    assert diff.histogram()[255] < count * 0.12


@pytest.mark.parametrize("rule", [
    "background-clip:text; color:transparent",
    "background-clip:text; --clear:transparent; color:var(--clear)",
    "-webkit-background-clip:text; -webkit-text-fill-color:transparent",
    "background-clip:text; color:rgba(255,255,255,0)",
])
def test_gradient_follows_the_text_without_filling_counters(engine, rule):
    text, images = render(engine, GRADIENT + rule)
    assert text == "BOOK"
    _, controls = render(engine, "color:black")
    for image, control in zip(images, controls):
        assert_similar_ink(image, control)
        assert image.getpixel((12, 12)) == (255, 255, 255)
        colors = image.getcolors(65536)
        assert sum(n for n, (r, _, b) in colors if r > b + 20) > 500
        assert sum(n for n, (r, _, b) in colors if b > r + 20) > 500


@pytest.mark.parametrize("separator", ["<br>", " "], ids=["forced", "wrapped"])
def test_multiline_inline_runs_share_the_same_clip(engine, separator):
    html = f"<div>AV<span>oid</span>{separator}LOOP</div>"
    extra = "div { width:210px } span { font-size:40px; letter-spacing:2px }"
    text, images = render(engine, "background-color:#114499; background-clip:text; color:transparent", html, extra)
    _, controls = render(engine, "color:black", html, extra)
    assert "".join(text.split()) == "AVoidLOOP"
    for image, control in zip(images, controls):
        assert_similar_ink(image, control)
        for line in (image, control):
            assert ink(line).crop((0, 0, 315, 95)).getbbox() is not None
            assert ink(line).crop((0, 100, 315, 195)).getbbox() is not None


def test_empty_text_does_not_paint_a_rectangle_or_clip_the_next_element(engine):
    _, images = render(engine, GRADIENT + "background-clip:text; height:55px",
                       "<div></div><p>After</p>", "p { background:#117733; height:75px }")
    for image in images:
        assert image.getpixel((12, 12)) == (255, 255, 255)
        r, g, b = image.getpixel((350, 130))
        assert g > r + 50 and g > b + 50


def test_clipping_one_layer_preserves_the_other_background(engine):
    text, images = render(engine, """
        background-image:linear-gradient(red,red),linear-gradient(#117733,#117733);
        background-clip:text,border-box;
        color:transparent
    """)
    assert text == "BOOK"
    for image in images:
        r, g, b = image.getpixel((12, 12))
        assert g > r + 50 and g > b + 50
        assert sum(n for n, (r, g, _) in image.getcolors(65536) if r > g + 80) > 1500


def test_opaque_white_is_not_a_transparent_foreground(engine):
    text, images = render(engine, GRADIENT + "background-clip:text;color:white")
    assert text == "BOOK"
    for image in images:
        assert ink(image).histogram()[255] < 500
