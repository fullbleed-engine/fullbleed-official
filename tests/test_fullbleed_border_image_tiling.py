from pathlib import Path
import runpy

import fullbleed
import pypdfium2 as pdfium
import pytest


def test_border_image_space_tiles_and_center_scale_fallbacks(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    script = Path(__file__).resolve().parents[1] / "tools/smoke_border_image_tiling.py"
    report = runpy.run_path(str(script))["check"](tmp_path)
    assert report["ok"], [case["name"] for case in report["cases"] if not case["ok"]]


@pytest.mark.parametrize(
    "angle,stops,repeat,points",
    [
        # The first and last samples are in the corner slices.
        ("to right", "red 0px 12px, blue 12px 24px", "stretch", [(x, 6) for x in range(6, 144, 12)]),
        ("to bottom", "red 0% 12.5%, blue 12.5% 25%", "stretch", [(72, y) for y in range(6, 96, 12)]),
        # The first red band starts before the source image and repeats at x=6.
        ("to right", "red -18px -6px, blue -6px 6px", "stretch", [(x, 48) for x in range(12, 132, 12)]),
        # With a 6px border, the 120px-wide source strip rounds to two
        # 66px tiles. Each must carry all ten cycles of the source strip.
        (
            "to right",
            "red 0px 6px, blue 6px 12px",
            "round stretch",
            [(6 + tile * 66 + (i + 0.5) * 3.3, 3) for tile in range(2) for i in range(20)],
        ),
    ],
    ids=["horizontal-length", "vertical-percentage", "shifted-origin", "round-horizontal"],
)
def test_repeating_linear_gradient_is_resolved_before_border_slicing(angle, stops, repeat, points):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    width = 6 if repeat.startswith("round") else 12
    css = f"""
        @page {{ size: 144px 96px; margin: 0 }}
        body {{ margin: 0 }}
        div {{ box-sizing: border-box; width: 144px; height: 96px;
               border: {width}px solid black;
               border-image-source: repeating-linear-gradient({angle}, {stops});
               border-image-slice: 12 fill;
               border-image-repeat: {repeat}; }}
    """
    html = "<html><body><div></div></body></html>"
    engine = fullbleed.PdfEngine()
    data = bytes(engine.render_pdf(html, css))
    assert data == bytes(engine.compile_pdf(html, css).render_pdf())
    doc = pdfium.PdfDocument(data)
    try:
        page = doc[0]
        bitmap = page.render(scale=4)
        try:
            image = bitmap.to_pil().convert("RGB")
        finally:
            bitmap.close()
            page.close()
    finally:
        doc.close()
    colors = [image.getpixel((round(3 * x), round(3 * y))) for x, y in points]
    assert colors == [(255, 0, 0), (0, 0, 255)] * (len(points) // 2)
