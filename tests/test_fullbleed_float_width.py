"""Keep the title next to a short floated label visible in the saved PDF."""
from importlib.resources import files
from io import BytesIO

import fullbleed
from PIL import Image
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


def _render(tag, rules, container=""):
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = fullbleed.PdfEngine(font_files=[str(font)])
    html = (
        f'<section><{tag} class="label">09:30</{tag}>'
        '<h1>Hill Market</h1></section>'
    )
    css = """
        @page { size: 320pt 120pt; margin: 16pt }
        * { margin: 0; box-sizing: border-box }
        body { font: 12pt/18pt Inter; color: #174d3d }
        h1 { font: bold 22pt/26pt Inter }
        .label { padding: 4pt 9pt; background: #efc16c; color: #482800 }
    """ + f"section {{ {container} }} .label {{ {rules} }}"
    pdf = bytes(engine.render_pdf(html, css))
    assert bytes(engine.compile_pdf(html, css).render_pdf()) == pdf
    page, = PdfReader(BytesIO(pdf)).pages
    text = page.extract_text()
    assert text.count("09:30") == 1 and text.count("Hill Market") == 1
    preview, = engine.render_image_pages(html, css, 144)
    with Image.open(BytesIO(preview)) as image:
        native = image.convert("RGB")
    with pdfium.PdfDocument(pdf) as saved:
        rendered = saved[0]
        bitmap = rendered.render(scale=2)
        try:
            external = bitmap.to_pil().convert("RGB").copy()
        finally:
            bitmap.close()
            rendered.close()
    return native, external


def _geometry(image):
    assert image.size == (640, 240)
    badge = [x for x in range(640) if image.getpixel((x, 36)) == (239, 193, 108)]
    # Text extraction can still succeed when a later paint hides the title.
    heading = [
        x for x in range(640)
        if any(image.getpixel((x, y)) == (23, 77, 61) for y in range(36, 80))
    ]
    assert badge and heading
    assert 212 <= max(heading) - min(heading) <= 222
    return min(badge), max(badge), min(heading), max(heading)


@pytest.mark.parametrize("side", ["right", "left"])
@pytest.mark.parametrize("tag", ["p", "div", "span"])
def test_auto_float_shrinks_to_the_label_and_leaves_room_for_the_heading(tag, side):
    auto = _render(tag, f"float: {side}")
    explicit = _render("p", f"float: {side}; width: fit-content")
    for image, control in zip(auto, explicit):
        start, end, left, right = _geometry(image)
        assert 95 < end - start < 112
        if side == "right":
            assert right < start and end == 607
        else:
            assert start == 32 and end < left
        assert image.tobytes() == control.tobytes()


def test_auto_float_resolves_padding_against_the_containing_block():
    percent = _render("p", "float: right; padding-inline: 6.25%")
    fixed = _render("p", "float: right; padding-inline: 18pt")
    for image, control in zip(percent, fixed):
        start, end, _, right = _geometry(image)
        assert end == 607 and right < start and 130 < end - start < 148
        assert image.tobytes() == control.tobytes()


@pytest.mark.parametrize("side", ["left", "right"])
def test_a_full_width_float_pushes_the_heading_down(side):
    for image in _render("p", f"float: {side}; width: 100%"):
        assert image.getpixel((32, 36)) == image.getpixel((607, 36)) == (239, 193, 108)
        ink = image.crop((0, 84, 640, 160))
        heading = [
            x for x in range(640)
            if any(ink.getpixel((x, y)) == (23, 77, 61) for y in range(ink.height))
        ]
        assert heading and 212 <= max(heading) - min(heading) <= 222


def test_definite_float_width_is_respected():
    for image in _render("p", "float: right; width: 62pt"):
        start, end, _, right = _geometry(image)
        assert right < start and (start, end) == (484, 607)


@pytest.mark.parametrize("container", ["display: flex", "display: grid; grid-template-columns: 1fr 2fr"])
def test_float_does_not_change_item_sizing(container):
    floated = _render("div", "float: right", container)
    control = _render("div", "", container)
    for image, reference in zip(floated, control):
        assert image.tobytes() == reference.tobytes()


def test_half_width_float_uses_the_full_containing_block():
    percentage = _render("p", "float: right; width: 50%")
    fixed = _render("p", "float: right; width: 144pt")
    for image, reference in zip(percentage, fixed):
        assert image.tobytes() == reference.tobytes()
        start, end, _, right = _geometry(image)
        assert right < start and (start, end) == (320, 607)


@pytest.mark.parametrize("side", ["left", "right"])
def test_a_float_does_not_shorten_an_empty_block_background(side):
    engine = fullbleed.PdfEngine()
    css = """
        @page { size: 260pt 120pt; margin: 10pt }
        * { margin: 0 }
        aside { width: 54pt; height: 24pt; background: #efc16c }
        article { height: 72pt; background: #174d3d }
    """ + f"aside {{ float: {side} }}"
    html = "<section><aside></aside><article></article></section>"
    page, = engine.render_image_pages(html, css, 144)
    with Image.open(BytesIO(page)) as image:
        rgb = image.convert("RGB")
        assert rgb.getpixel((32 if side == "left" else 488, 36)) == (239, 193, 108)
        assert rgb.getpixel((32, 112)) == rgb.getpixel((488, 112)) == (23, 77, 61)
