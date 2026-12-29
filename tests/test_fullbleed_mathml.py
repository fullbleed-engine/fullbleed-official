"""Inspect formulas in saved PDFs using independent text and pixel readers."""

import runpy
from importlib.resources import files
from io import BytesIO
from pathlib import Path

import fullbleed
import pytest

pdfium = pytest.importorskip("pypdfium2")
PdfReader = pytest.importorskip("pypdf").PdfReader
Image = pytest.importorskip("PIL.Image")

CSS = """
@page { size: 360pt 180pt; margin: 18pt }
body { margin: 0; font: 16pt/1.25 Study, 'Noto Sans Math'; color:#172840 }
p { margin: 0 0 8pt }
"""
FRACTION = "<mfrac><mn>3</mn><mn>4</mn></mfrac>"
MATH = f"<math>{FRACTION}</math>"
# Both branches of the default KaTeX output must exist in the test. The
# annotation is metadata and the second branch carries the HTML equivalent.
KATEX = (
    '<span class="katex"><span class="katex-mathml">'
    '<math xmlns="http://www.w3.org/1998/Math/MathML"><semantics>'
    f"<mrow>{FRACTION}</mrow>"
    r'<annotation encoding="application/x-tex">\frac{3}{4}</annotation>'
    "</semantics></math></span>"
    '<span class="katex-html" aria-hidden="true"><span>4</span><span>3</span></span></span>'
)


@pytest.fixture(scope="module")
def engine():
    if not hasattr(fullbleed, "PdfEngine"):
        pytest.skip("requires an installed native wheel")
    bundle = fullbleed.AssetBundle()
    fonts = files("fullbleed_assets").joinpath("fonts")
    for name, path in (
        ("Study", "NotoSans-Regular.ttf"),
        ("Noto Sans Math", "NotoSansMath-Regular.ttf"),
    ):
        bundle.add_file(str(fonts.joinpath(path)), fullbleed.AssetKind.Font, name=name)
    result = fullbleed.PdfEngine(document_timestamp="2026-01-01T00:00:00Z")
    result.register_bundle(bundle)
    return result


def inspect(data, page=0):
    with pdfium.PdfDocument(data) as doc:
        pdf = doc[page]
        image = pdf.render(scale=3).to_pil().convert("L")
        text = pdf.get_textpage().get_text_bounded()
    return text, image


def bands(image):
    # Pair contiguous ink rows, independently of glyph order and ActualText.
    result = []
    for y in range(image.height):
        line = image.crop((0, y, image.width, y + 1))
        if line.getextrema()[0] >= 165:
            continue
        if not result or y > result[-1][1] + 1:
            result.append([y, y])
        else:
            result[-1][1] = y
    return result


@pytest.mark.parametrize(
    "markup, extra",
    [
        (MATH, ""),
        (KATEX, ""),
        (KATEX, ".katex-mathml{position:absolute;clip:rect(1px,1px,1px,1px)}"),
        ('<span class="katex">' + MATH + "</span>", ""),
    ],
)
def test_inline_fraction_keeps_the_line_and_paints_one_copy(engine, markup, extra):
    raw = engine.render_pdf(f"<p>W {markup} Z</p>", CSS + extra)
    text, image = inspect(raw)
    assert text.count("3/4") == 1
    assert "frac" not in text
    # pypdf reads the painted glyphs even if a reader substitutes 3/4.
    page = PdfReader(BytesIO(raw), strict=True).pages[0]
    painted = page.extract_text()
    assert painted.count("3") == painted.count("4") == 1
    assert "W" in painted and "Z" in painted and "frac" not in painted
    assert b"/ActualText (3/4)" in page.get_contents().get_data()
    assert not list(page.images)
    # The fraction lies between the two unbroken letters. Both letters must
    # straddle the bar, and the bar must separate the two numeral shapes.
    columns = bands(image.transpose(Image.Transpose.TRANSPOSE))
    assert len(columns) == 3
    left, parts, right = [
        bands(image.crop((x1, 0, x2 + 1, image.height))) for x1, x2 in columns
    ]
    assert len(left) == len(right) == 1
    assert abs(left[0][0] - right[0][0]) < 4
    assert len(parts) == 3, parts
    top, bar, bottom = parts
    assert top[1] - top[0] > 12 and bottom[1] - bottom[0] > 12
    assert 0 <= bar[1] - bar[0] <= 5
    assert left[0][0] < bar[0] < left[0][1]


def test_display_fraction_is_centered_and_clear_of_surrounding_paragraphs(engine):
    data = engine.render_pdf(
        f'<p>Before</p><math display="block">{FRACTION}</math><p>After</p>', CSS
    )
    text, image = inspect(data)
    assert text.index("Before") < text.index("3/4") < text.index("After")
    lines = bands(image)
    assert len(lines) == 5
    y = lines[2][0]
    pixels = [x for x in range(image.width) if image.getpixel((x, y)) < 165]
    assert max(pixels) - min(pixels) >= 28
    assert abs(min(pixels) + max(pixels) - image.width) < 5


@pytest.mark.parametrize(
    "expression,expected",
    [
        ("<mfrac>" + FRACTION + "<mn>7</mn></mfrac>", "(3/4)/7"),
        ("<msup>" + FRACTION + "<mn>2</mn></msup>", "(3/4)^2"),
        (
            "<msup><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow><mn>2</mn></msup>",
            "(x+y)^2",
        ),
        ("<munderover><mo>∑</mo><mi>i</mi><mi>n</mi></munderover>", "∑_i^n"),
        ("<msqrt><mi>b</mi><mo>+</mo><mn>4</mn></msqrt>", "sqrt(b+4)"),
        ("<msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup>", "x_i^2"),
        (
            "<mfrac><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mn>10</mn></mfrac>",
            "(a+b)/10",
        ),
        ("<mfrac><mn>1</mn><mn>8</mn></mfrac><mo>+</mo>" + FRACTION, "1/8+3/4"),
    ],
)
def test_replacement_preserves_grouping(engine, expression, expected):
    raw = engine.render_pdf(f'<math display="block">{expression}</math>', CSS)
    text, _ = inspect(raw)
    assert expected in text


def test_table_nested_math_and_following_cell_remain_visible(engine):
    raw = engine.render_pdf(
        f"<table><tr><td>{MATH}</td><td>cup</td></tr></table>",
        CSS + "td{padding:5pt;border-bottom:1pt solid black}",
    )
    text, _ = inspect(raw)
    assert "3/4" in text and "cup" in text


def test_unrecognized_or_incomplete_math_keeps_source_content(engine):
    for markup in (
        "<math><mfrac><mn>123</mn></mfrac></math>",
        "<math><unknown><mi>123</mi></unknown></math>",
        KATEX.replace('class="katex-html"', 'class="other"').replace(
            ">4</span>", ">123</span>"
        ),
        KATEX.replace('<span class="katex">', '<span class="katex">123 '),
    ):
        data = engine.render_pdf("<p>" + markup + "</p>", CSS)
        assert "123" in PdfReader(BytesIO(data)).pages[0].extract_text()


def test_repeated_formulas_are_atomic_across_pages(engine):
    html = "".join(f"<p>Part {i} {MATH} cup</p>" for i in range(20))
    raw = engine.render_pdf(html, CSS)
    assert raw == engine.render_pdf(html, CSS)
    with pdfium.PdfDocument(raw) as doc:
        assert len(doc) > 1
        total = 0
        for page in doc:
            text = page.get_textpage().get_text_bounded()
            assert text.count("3/4") == text.count("cup") == text.count("Part") > 0
            total += text.count("3/4")
        assert total == 20


@pytest.mark.parametrize(
    "rule",
    [
        "math {display:none}",
        "math mrow .private {display:none}",
        "math mn.private {visibility:hidden}",
    ],
)
def test_math_respects_hidden_content(engine, rule):
    markup = (
        '<math><mrow><mn class="private">987</mn><mo>+</mo><mn>6</mn></mrow></math>'
    )
    data = engine.render_pdf(f"<p>Before {markup} After</p>", CSS + rule)
    page = PdfReader(BytesIO(data)).pages[0]
    text = page.extract_text()
    assert "Before" in text and "After" in text
    assert "987" not in text and "987" not in inspect(data)[0]


@pytest.mark.parametrize("profile", ["tagged", "standard"])
def test_explicit_reading_survives_in_saved_stream(profile):
    settings = {} if profile == "standard" else {"pdf_profile": profile}
    doc = fullbleed.PdfEngine(**settings)
    data = doc.render_pdf(f'<math alttext="three quarters">{FRACTION}</math>', CSS)
    reader = PdfReader(BytesIO(data), strict=True)
    stream = reader.pages[0].get_contents().get_data()
    assert stream.count(b"/ActualText (three quarters)") == 1
    assert stream.count(b" BDC") + stream.count(b" BMC") == stream.count(b"EMC")
    if profile == "tagged":
        assert b"/Formula " in stream
        assert "/StructTreeRoot" in reader.trailer["/Root"]
    else:
        assert "/StructTreeRoot" not in reader.trailer["/Root"]


def test_worksheet_uses_bundled_fonts_and_prints_one_page(tmp_path):
    script = Path(__file__).resolve().parents[1] / "examples" / "mathml" / "pendulum.py"
    runpy.run_path(str(script))["render"](tmp_path)
    data = (tmp_path / "pendulum.pdf").read_bytes()
    document = PdfReader(BytesIO(data), strict=True)
    assert len(document.pages) == 1
    assert not list(document.pages[0].images)
    text, _ = inspect(data)
    for value in (
        "T = 2 pi sqrt(L/g)",
        "(T_2)/(T_1)=sqrt((L_2)/(L_1))=sqrt(4)=2",
        "g=9.81 m/s^2",
        "10.03 s",
        "20.06 s",
    ):
        assert text.count(value) == 1
    with Image.open(tmp_path / "pendulum.png") as image:
        assert image.size == (1080, 1512)
