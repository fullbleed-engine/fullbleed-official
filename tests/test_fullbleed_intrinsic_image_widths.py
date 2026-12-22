"""Check a percentage image and the box that measures it in the saved PDF."""

import base64
from io import BytesIO

import fullbleed
from PIL import Image
import pypdfium2 as pdfium
import pytest


@pytest.fixture(scope="module", params=["png", "svg"])
def image_uri(request):
    if request.param == "png":
        output = BytesIO()
        Image.new("RGB", (80, 30), "#3366cc").save(output, format="PNG")
        mime, data = "image/png", output.getvalue()
    else:
        mime = "image/svg+xml"
        data = (
            b'<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30">'
            b'<rect width="80" height="30" fill="#3366cc"/></svg>'
        )
    return f"data:{mime};base64," + base64.b64encode(data).decode("ascii")


@pytest.mark.parametrize("parent,width,room,box,ink", [
    ("fit-content", "100%", 240, 80, 80),
    ("fit-content", "50%", 240, 80, 40),
    ("fit-content", "100%", 48, 48, 48),
    ("max-content", "calc(50% + 8px)", 240, 80, 48),
    ("min-content", "100%", 240, 0, 0),
    ("160px", "100%", 240, 160, 160),
    ("160px", "50%", 240, 160, 80),
])
def test_percentage_image_uses_natural_width_before_layout(image_uri, parent, width, room, box, ink):
    html = f'<div><img src="{image_uri}" alt="Logo"></div>'
    css = f"""
        @page {{ size: 240px 120px; margin: 0 }}
        body {{ margin: 0; width: {room}px }}
        div {{ width: {parent}; background: #ccffcc }}
        img {{ display: block; width: {width} }}
    """
    data = bytes(fullbleed.PdfEngine().render_pdf(html, css))
    with pdfium.PdfDocument(data) as document:
        assert len(document) == 1
        page = document[0].render(scale=96 / 72).to_pil().convert("RGB")
        # On this scanline the image is blue and the rest of its parent
        # is green. The white area beyond the box belongs to the page.
        line = [page.getpixel((x, 5)) for x in range(240)]
        assert line.count((51, 102, 204)) == ink
        assert line.count((204, 255, 204)) == box - ink
        assert line.count((255, 255, 255)) == 240 - box
