"""Single-column vertical text, consecutive digits and horizontal controls."""

from importlib.resources import files
from io import BytesIO

import fullbleed
import pypdfium2 as pdfium
import pytest
from PIL import Image, ImageChops
from pypdf import PdfReader


@pytest.fixture(scope="module")
def engine():
    engine = fullbleed.PdfEngine()
    assets = fullbleed.AssetBundle()
    font = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    assets.add_file(str(font), fullbleed.AssetKind.Font, name="Sample")
    engine.register_bundle(assets)
    return engine


def render(engine, value, content="12", mode="vertical-rl", surround=True):
    css = """
        @page { size: 200px 280px; margin: 0 }
        * { margin: 0; padding: 0 }
        div { width: 160px; height: 260px; text-orientation: upright;
              font: 24px/32px Sample; writing-mode: %s }
        span { color: #d72435; text-combine-upright: %s }
    """ % (mode, value)
    body = f"<span>{content}</span>"
    if surround:
        body = "A" + body + "Z"
    html = f"<div>{body}</div>"
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    pdf = PdfReader(BytesIO(data))
    assert len(pdf.pages) == 1
    text = "".join(pdf.pages[0].extract_text().split())
    assert text == (f"A{content}Z" if surround else content)
    with pdfium.PdfDocument(data) as document:
        page = document[0]
        bitmap = page.render(scale=2)
        try:
            preview = bitmap.to_pil().convert("RGB").copy()
        finally:
            bitmap.close()
            page.close()
    native = Image.open(BytesIO(bytes(engine.render_image_pages(html, css, 144)[0]))).convert("RGB")
    return [preview, native]


def boxes(page):
    red, green, _ = page.split()
    number = ImageChops.subtract(red, green).point(lambda x: 255 if x > 100 else 0).getbbox()
    black = red.point(lambda x: 255 if x < 80 else 0).getbbox()
    return number, black


@pytest.mark.parametrize("mode,center", [("vertical-rl", 216), ("vertical-lr", 24)])
def test_styled_number_and_neighbors_share_one_vertical_column(engine, mode, center):
    for page in render(engine, "digits 2", mode=mode):
        number, letters = boxes(page)
        assert abs((number[0] + number[2]) / 2 - center) < 5
        assert abs((letters[0] + letters[2]) / 2 - center) < 5
        assert 8 < number[2] - number[0] <= 36
        assert 12 < number[3] - number[1] <= 36
        assert letters[1] < number[1] < number[3] < letters[3]
        band = page.crop((0, number[1], page.width, number[3]))
        assert not band.getchannel("R").point(lambda x: 255 if x < 80 else 0).getbbox()


@pytest.mark.parametrize(
    "value,content",
    [("digits", "12"), ("digits 3", "123"), ("digits 4", "1234"), ("all", "AB")],
)
def test_combined_run_fits_one_em(engine, value, content):
    for page in render(engine, value, content, surround=False):
        number, _ = boxes(page)
        assert 16 < number[2] - number[0] <= 36
        assert 12 < number[3] - number[1] <= 36


def test_do_not_combine_a_prefix_or_affect_horizontal_text(engine):
    for value, content, mode in [
        ("digits 2", "123", "vertical-rl"),
        ("digits 5", "123", "vertical-rl"),
        ("all", "1234", "horizontal-tb"),
    ]:
        result = render(engine, value, content, mode)
        control = render(engine, "none", content, mode)
        for got, expected in zip(result, control):
            assert not ImageChops.difference(got, expected).getbbox()


@pytest.mark.parametrize("value", ["none", "digits 2"])
def test_changing_the_number_color_keeps_the_run_on_the_same_axis(engine, value):
    split = render(engine, value)
    together = render(engine, value, "A12Z", surround=False)
    # The all-red version also exercises a sequence inside a longer text node.
    for styled, uniform in zip(split, together):
        _, letters = boxes(styled)
        whole, _ = boxes(uniform)
        assert abs(whole[1] - letters[1]) < 2
        assert abs(whole[3] - letters[3]) < 2
        assert abs((whole[0] + whole[2]) / 2 - 216) < 5
