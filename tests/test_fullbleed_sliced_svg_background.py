"""One source image can cross a page break without belonging to every page."""

from importlib.resources import files
from io import BytesIO
from urllib.parse import quote

import fullbleed
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


@pytest.mark.parametrize(
    "position,repeat,decoration,visible",
    [
        ("top", "no-repeat", "slice", [{5, 15}, set(), set()]),
        ("center", "no-repeat", "slice", [set(), {45, 55}, set()]),
        ("bottom", "no-repeat", "slice", [set(), set(), {85, 95}]),
        ("90px", "no-repeat", "slice", [{95}, {5}, set()]),
        ("top", "no-repeat", "clone", [{5, 15}] * 3),
        ("top", "repeat-y", "slice", [set(range(5, 100, 10))] * 3),
    ],
)
def test_sliced_svg_background_pages(position, repeat, decoration, visible):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    icon = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <rect width="20" height="20" fill="#ff00ff"/></svg>"""
    css = f"""
        @page {{ size: 144px 120px; margin: 10px }}
        * {{ margin: 0 }}
        body {{ font: 12px/20px Inter }}
        section {{ background-image: url("data:image/svg+xml,{quote(icon)}");
                   background-repeat: {repeat}; background-position: right {position};
                   background-size: 20px 20px; box-decoration-break: {decoration} }}
        p {{ height: 50px }}
    """
    rows = "".join(f"<p>Record {i}</p>" for i in range(6))
    html = f"<html><body><section>{rows}</section></body></html>"
    engine = fullbleed.PdfEngine(
        font_files=[str(files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf"))]
    )
    direct = bytes(engine.render_pdf(html, css))
    assert direct == bytes(engine.compile_pdf(html, css).render_pdf())
    reader = PdfReader(BytesIO(direct))
    assert len(reader.pages) == 3
    pdf = pdfium.PdfDocument(direct)
    try:
        for i, expected in enumerate(visible):
            page = pdf[i]
            bitmap = page.render(scale=4)
            try:
                image = bitmap.to_pil().convert("RGB")
            finally:
                bitmap.close()
                page.close()
            # The 100px content area maps to 300 raster pixels at 288 dpi.
            painted = {
                y for y in range(5, 100, 10)
                if image.getpixel((124 * 3, (10 + y) * 3)) == (255, 0, 255)
            }
            assert painted == expected
            record = reader.pages[i]
            assert record.extract_text().split() == ["Record", str(2 * i), "Record", str(2 * i + 1)]
            # A hidden copy behind the fragment clip still bloats the page stream.
            assert (b"1 0 1 rg" in record.get_contents().get_data()) == bool(expected)
    finally:
        pdf.close()
