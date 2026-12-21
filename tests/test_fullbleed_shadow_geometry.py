"""Shadow geometry in the saved PDF, display-list previews and PDF previews."""

from importlib.resources import files
from io import BytesIO

import fullbleed
from PIL import Image
import pypdfium2 as pdfium
import pytest


def _views(tmp_path, engine, html, css):
    pdf = bytes(engine.render_pdf(html, css))
    assert pdf == bytes(engine.compile_pdf(html, css).render_pdf())
    path = tmp_path / "paint.pdf"
    path.write_bytes(pdf)
    images = []
    with pdfium.PdfDocument(pdf) as doc:
        for page in doc:
            bitmap = page.render(scale=96 / 72)
            try:
                images.append(bitmap.to_pil().convert("RGB"))
            finally:
                bitmap.close()
                page.close()
    yield "pdfium", images
    for name, pages in (
        ("native", engine.render_image_pages(html, css, 96)),
        ("finalized", engine.render_finalized_pdf_image_pages(str(path), 96)),
    ):
        yield name, [Image.open(BytesIO(bytes(page))).convert("RGB") for page in pages]


@pytest.mark.parametrize("decoration", ["", "slice", "clone"], ids=["default", "slice", "clone"])
@pytest.mark.parametrize("blur", [0, 8])
def test_inset_shadow_at_page_breaks(tmp_path, decoration, blur):
    # Six 50px rows fill three 100px page areas. The middle slice has
    # side shadows but no upper or lower edge, even with rounded corners.
    rows = "".join(f"<p>Row {i}</p>" for i in range(6))
    html = f"<html><body><section>{rows}</section></body></html>"
    rule = f"box-decoration-break: {decoration}" if decoration else ""
    css = f"""
        @page {{ size: 144px 120px; margin: 10px }}
        * {{ margin: 0 }}
        body {{ font: 12px/20px Inter }}
        section {{ background: white; border-radius: 24px;
                   box-shadow: inset 0 0 {blur}px 12px black; {rule} }}
        p {{ height: 50px }}
    """
    engine = fullbleed.PdfEngine(
        font_files=[str(files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf"))]
    )
    clone = decoration == "clone"
    for mode, images in _views(tmp_path, engine, html, css):
        assert len(images) == 3
        for index, image in enumerate(images):
            for point, dark in [
                ((72, 15), clone or index == 0),
                ((72, 105), clone or index == 2),
                ((15, 42), True),
                ((72, 60), False),
                ((15, 5), False),
                ((15, 115), False),
            ]:
                level = image.getpixel(point)[0]
                assert (level < 40 if dark else level > 245), (mode, index, point, level)


@pytest.mark.parametrize("blur", [0, 8])
@pytest.mark.parametrize(
    "surface",
    [
        "",
        "background: rgba(255,255,0,.5)",
        "background: white; background-clip: padding-box; border: 12px solid transparent",
    ],
    ids=["clear", "translucent", "transparent-border"],
)
def test_outer_shadow_leaves_the_border_box_clear(tmp_path, surface, blur):
    html = "<html><body><div></div></body></html>"
    css = f"""
        @page {{ size: 160px 120px; margin: 0 }}
        * {{ margin: 0; box-sizing: border-box }}
        body {{ padding: 30px; background: #cceeff }}
        div {{ width: 100px; height: 60px; border-radius: 24px; {surface} }}
    """
    engine = fullbleed.PdfEngine()
    reference = dict(_views(tmp_path, engine, html, css))
    css += f"div {{ box-shadow: 6px 4px {blur}px 14px #bf003b }}"
    for mode, (image,) in _views(tmp_path, engine, html, css):
        plain, = reference[mode]
        # Check the center, border, and a point inside the curved edge.
        for point in [(80, 60), (35, 60), (40, 40), (5, 60)]:
            assert image.getpixel(point) == plain.getpixel(point), (mode, point)
        # The upper-left corner is outside the rounded border, inside
        # its bounding rectangle. Clipping to a square would erase it.
        for point in [(33, 33), (138, 60)]:
            assert image.getpixel(point)[1] < plain.getpixel(point)[1] - 40, (mode, point)


@pytest.mark.parametrize("shadow", ["inset 0 0 0 10px", "0 0 0 10px"])
@pytest.mark.parametrize("border", ["0", "8px 0 0 18px"])
def test_shadows_use_fitted_corner_radii(tmp_path, shadow, border):
    html = "<html><body><div></div></body></html>"
    css = f"""
        @page {{ size: 160px 100px; margin: 0 }}
        * {{ margin: 0; box-sizing: border-box }}
        body {{ padding: 20px }}
        div {{ width: 120px; height: 60px; background: #fee;
               border: solid transparent; border-width: {border};
               box-shadow: {shadow} #0055ff }}
    """
    # Both vertical sums are 120px on a 60px box. All radii must
    # shrink by half before subtracting border widths or adding spread.
    engine = fullbleed.PdfEngine()
    expected = dict(_views(tmp_path, engine, html, css + "div { border-radius: 40px 20px }"))
    for mode, (actual,) in _views(tmp_path, engine, html, css + "div { border-radius: 80px 40px }"):
        assert actual.tobytes() == expected[mode][0].tobytes(), mode
