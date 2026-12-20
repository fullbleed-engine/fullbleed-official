from pathlib import Path
import runpy

import fullbleed
import pytest


def test_border_image_source_overlap_and_destination_widths(tmp_path):
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("fullbleed native extension is not available")
    script = Path(__file__).resolve().parents[1] / "tools/smoke_border_image_slices.py"
    report = runpy.run_path(str(script))["check"](tmp_path)
    assert report["ok"], [case["name"] for case in report["cases"] if not case["ok"]]


@pytest.mark.parametrize(
    "property_name,compact,spaced",
    [
        ("border-image", "25%/10px", "25% / 10px"),
        ("border-image", "25% fill/8px/0", "25% fill / 8px / 0"),
        ("border-image", "25%//2px", "25% / / 2px"),
        ("mask-border", "25%/10px", "25% / 10px"),
        ("border-image", "25%30%/5%10%round", "25% 30% / 5% 10% round"),
        ("mask-border", "25%30%/5%10%round", "25% 30% / 5% 10% round"),
    ],
)
def test_compact_border_image_separators_survive_minification(property_name, compact, spaced):
    html = "<div></div>"
    css = """
        @page { size: 160px 120px; margin: 0 }
        body { margin: 0 }
        div { margin: 20px; width: 100px; height: 60px;
              background: #ffeabb; border: 10px solid transparent }
    """
    engine = fullbleed.PdfEngine()
    prefix = f"div {{ {property_name}: linear-gradient(#1185ab, #1185ab) "
    expected = bytes(engine.render_pdf(html, css + prefix + spaced + " }"))
    assert expected != bytes(engine.render_pdf(html, css))
    for source in (prefix, prefix.rstrip()):
        compact_css = css + source + compact + " }"
        assert bytes(engine.render_pdf(html, compact_css)) == expected
        assert bytes(engine.compile_pdf(html, compact_css).render_pdf()) == expected
