"""Synthetic slant must preserve ink placement and searchable text."""

from importlib import resources
from io import BytesIO
import math

import fullbleed
import pytest
from pypdf import PdfReader


def _engine():
    engine = fullbleed.PdfEngine()
    bundle = fullbleed.AssetBundle()
    regular = resources.files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle.add_file(str(regular), fullbleed.AssetKind.Font, name="Example")
    engine.register_bundle(bundle)
    return engine


@pytest.mark.parametrize(
    "style, shear",
    [("italic", 0.25), ("oblique 20deg", math.tan(math.radians(20))),
     ("oblique -14deg", math.tan(math.radians(-14)))],
)
@pytest.mark.parametrize(
    "size, phase_x, phase_y",
    [(16, 0.125, 0.175), (28, 0.200, 0.200)],
)
def test_slant_reuses_the_upright_outline_about_the_ink_baseline(
    style, shear, size, phase_x, phase_y
):
    engine = _engine()
    # Non-ASCII runs retain the paint forms and separate text layer.
    html = "<p>ÁÁÁÁ</p><p>ÁÁÁÁ</p>"
    css = f"""
        @page {{ size: 320px 200px; margin: 0 }}
        * {{ margin: 0 }}
        body {{ padding: 20px; font: {size}px/1.5 Example }}
        p {{ font-weight: 700 }}
        p:first-child {{ font-style: {style} }}
    """
    pdf = bytes(engine.render_pdf(html, css))
    assert bytes(engine.compile_pdf(html, css).render_pdf()) == pdf
    [page] = PdfReader(BytesIO(pdf)).pages
    assert page.extract_text().split() == ["ÁÁÁÁ", "ÁÁÁÁ"]

    # The previous direct outlines start slightly left of and above the
    # searchable text. Compute each origin independently in PDF space,
    # where the positive Y axis points up.
    matrix = (1, 0, 0, 1, 0, 0)
    stack, forms, text = [], [], []

    def compose(values):
        a, b, c, d, e, f = matrix
        u, v, w, z, x, y = map(float, values)
        return (
            a * u + c * v, b * u + d * v,
            a * w + c * z, b * w + d * z,
            a * x + c * y + e, b * x + d * y + f,
        )

    for args, op in page.get_contents().operations:
        if op == b"q":
            stack.append(matrix)
        elif op == b"Q":
            matrix = stack.pop()
        elif op == b"cm":
            matrix = compose(args)
        elif op == b"Do":
            forms.append((args[0], matrix))
        elif op == b"Tm":
            text.append(compose(args))

    assert not stack
    assert len(forms) == 8
    assert len({name for name, _ in forms}) == 1
    [slanted] = text
    assert slanted[2] == pytest.approx(shear, abs=1e-6)
    expected = (slanted[4] - phase_x, slanted[5] + phase_y)
    assert forms[0][1][4:] == pytest.approx(expected, abs=0.001)
    for (_, top), (_, bottom) in zip(forms[:4], forms[4:]):
        assert top[2] / top[3] == pytest.approx(shear, abs=1e-6)
        assert bottom[2] == 0
        assert top[4] + phase_x == pytest.approx(bottom[4], abs=0.001)
        assert top[5] == pytest.approx(expected[1], abs=0.001)
