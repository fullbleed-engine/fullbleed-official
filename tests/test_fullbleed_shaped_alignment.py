"""CSS alignment must use the advances of the glyphs in the PDF."""
from importlib.resources import files
from io import BytesIO

from fontTools.ttLib import TTFont
from pypdf import PdfReader
import pytest

import fullbleed


FONT = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
CSS = """
    @page { size: 360pt 130pt; margin: 0 }
    * { margin: 0; padding: 0 }
    body { font: 30pt/42pt Example }
    table { width: 100%; border-collapse: collapse }
"""


def _engine(font=FONT, **options):
    engine = fullbleed.PdfEngine(**options)
    bundle = fullbleed.AssetBundle()
    bundle.add_file(str(font), fullbleed.AssetKind.Font, name="Example")
    engine.register_bundle(bundle)
    return engine


def _runs(pdf):
    for page in PdfReader(BytesIO(bytes(pdf)), strict=True).pages:
        ops = page.get_contents().operations
        [origin] = [float(args[0]) for args, op in ops if op == b"Td"]
        [show] = [args[0] for args, op in ops if op in (b"TJ", b"Tj")]
        yield page.extract_text().strip(), origin, show


@pytest.mark.parametrize("align, factor", [("right", 1), ("center", 0.5)])
@pytest.mark.parametrize("html", [
    "<p>AVATAR</p>",
    "<table><tr><td>AVATAR</td></tr></table>",
])
def test_align_kerned_advances(align, factor, html):
    engine = _engine()
    pdf = engine.render_pdf(html, CSS + f"p, td {{ text-align: {align} }}")
    [(text, x, show)] = _runs(pdf)
    assert text == "AVATAR"
    # Compute the painted advance independently from the original font
    # metrics and the actual PDF TJ adjustments, in thousandths of an em.
    with TTFont(str(FONT)) as font:
        cmap = font.getBestCmap()
        units = sum(font["hmtx"][cmap[ord(c)]][0] for c in text)
        nominal = 30 * units / font["head"].unitsPerEm
    kerning = sum(float(item) for item in show if isinstance(item, (int, float))) * 0.03
    assert kerning == pytest.approx(6.6)
    # The existing CSS text paint phase can move the origin by 0.025 pt.
    assert x == pytest.approx((360 - nominal + kerning) * factor, abs=0.026)


def test_center_ligature_by_its_advance(tmp_path):
    # Give the ffi ligature a different advance from three separate letters.
    path = tmp_path / "sample.ttf"
    with TTFont(str(FONT), recalcTimestamp=False) as face:
        glyph = face.getBestCmap()[0xFB03]
        width, bearing = face["hmtx"][glyph]
        face["hmtx"][glyph] = (width + 200, bearing)
        face.save(path)
    engine = _engine(path)
    html = "<p>office</p>"
    css = CSS + "p { text-align: center }"
    [(text, x, run)] = _runs(engine.render_pdf(html, css))
    [(plain, unjoined, separate)] = _runs(engine.render_pdf(
        html, css + "p { font-variant-ligatures: none }"
    ))
    assert text == plain == "office"
    assert len(run) == 4 and len(separate) == 6
    assert unjoined - x == pytest.approx(3, abs=0.026)


@pytest.mark.parametrize("rule, options", [
    ("font-kerning: none", {}),
    ("", {"shape_text": False}),
    ("", {"unicode_metrics": False}),
])
def test_explicit_metric_controls_keep_the_nominal_width(rule, options):
    css = CSS + f"p {{ text-align: right; {rule} }}"
    [(_, x, _)] = _runs(_engine(**options).render_pdf("<p>AVATAR</p>", css))
    assert x == pytest.approx(360 - 110.85, abs=0.026)


@pytest.mark.parametrize("rule", ["text-align: center", "text-align: right",
                                  "text-align-last: right; text-indent: 8pt"])
@pytest.mark.parametrize("values", [
    ("AVATAR", "ABC"), ("ABC", "AVATAR"),
    ("AVATAR", "AVÉ"), ("AVÉ", "AVATAR"),
])
def test_reflow_uses_each_replacement_advance(values, rule):
    engine = _engine()
    html = "<p>{{name}}</p>"
    css = CSS + f"p {{ {rule} }}"
    expected = []
    for value in values:
        [(text, x, _)] = _runs(engine.render_pdf(html.replace("{{name}}", value), css))
        assert text == value
        expected.append(x)
    template = engine.compile_pdf(html, css)
    records = {"name": list(values)}
    batch = bytes(template.render_pdf_reflow_bindings(records))
    assert bytes(template.render_pdf_reflow_bindings(records)) == batch
    actual = list(_runs(batch))
    assert [r[0] for r in actual] == list(values)
    assert [r[1] for r in actual] == pytest.approx(expected, abs=0.001)


def _inline_origins(pdf):
    [page] = PdfReader(BytesIO(bytes(pdf)), strict=True).pages
    return [(float(args[0]), float(args[1]))
            for args, op in page.get_contents().operations if op == b"Td"]


@pytest.mark.parametrize("rule, options, adjustment", [
    ("", {}, -6.6),
    ("font-family: Example, serif", {}, -6.6),
    ("font-kerning: none", {}, 0),
    ("", {"shape_text": False}, 0),
    ("", {"unicode_metrics": False}, 0),
    ("letter-spacing: 1pt", {}, 6),
])
def test_inline_sibling_starts_at_painted_advance(rule, options, adjustment):
    html = '<p>AVATAR<span style="color: red">X</span></p>'
    pdf = _engine(**options).render_pdf(html, CSS + f"p {{ {rule} }}")
    origins = _inline_origins(pdf)
    # Noto Sans at 30 pt advances 110.85 pt before four kerning pairs.
    # Tracking instead advances each character separately, including before X.
    start, end = origins[0], origins[-1]
    assert end[1] == start[1]
    assert end[0] - start[0] == pytest.approx(110.85 + adjustment, abs=0.026)


def test_kerning_can_keep_the_next_inline_on_the_same_line():
    html = '<p>AVATAR <span style="color: red">X</span></p>'
    engine = _engine()
    css = CSS + "p { width: 133pt }"
    # AVATAR, a space and X fit only when the word's kerning is honored.
    first, last = _inline_origins(engine.render_pdf(html, css))
    assert first[1] == last[1]
    first, last = _inline_origins(engine.render_pdf(html, css + "p { font-kerning: none }"))
    assert first[1] != last[1]


@pytest.mark.parametrize("ending", ["sibling", "generated"])
def test_inline_rounding_is_per_run_not_per_word(ending):
    text = " ".join(["i"] * 20)
    html = f"<p><span>{text}</span>"
    css = CSS + "p { font-size: 12pt; font-kerning: none }"
    if ending == "sibling":
        html += '<span style="color:red">X</span>'
    else:
        css += 'span::after { content: "X"; color: red }'
    origins = _inline_origins(_engine().render_pdf(html + "</p>", css))
    # These 39 advances belong to a single run. Rounding each breakable
    # piece separately adds over 0.3 pt before the following X.
    with TTFont(str(FONT)) as font:
        cmap = font.getBestCmap()
        units = sum(font["hmtx"][cmap[ord(c)]][0] for c in text)
        width = 12 * units / font["head"].unitsPerEm
    assert origins[-1][1] == origins[0][1]
    assert origins[-1][0] - origins[0][0] == pytest.approx(width, abs=0.026)


def test_words_share_a_paint_origin_when_an_inline_run_moves():
    engine = _engine()
    html = '<p><span style="color:green">inner depth</span><span style="color:red">X</span></p>'
    advances = []
    for offset in (0, 0.05, 0.25, 0.5):
        css = CSS + f"p {{ font-size: 18pt; margin-left: {offset}pt }}"
        first, second, following = _inline_origins(engine.render_pdf(html, css))
        assert first[1] == second[1] == following[1]
        assert first[0] == pytest.approx(offset, abs=0.026)
        advances.append(second[0] - first[0])
    # A subpixel translation can change the hinting offset of the run, but
    # it must not change the distance between its first and second words.
    assert advances == pytest.approx([advances[0]] * len(advances), abs=0.001)


def test_compiled_reflow_repositions_siblings_of_a_changed_word():
    engine = _engine()
    html = '<p><span style="color:green">{{word}} depth</span><span style="color:red">X</span></p>'
    css = CSS + "p { font-size: 18pt; margin-left: 0.25pt; width: 160pt }"
    template = engine.compile_pdf(html, css)
    for word in ("inner", "outer", "inner", "a longer description"):
        expected = engine.render_pdf(html.replace("{{word}}", word), css)
        actual = template.render_pdf_reflow_bindings({"word": [word]})
        assert _inline_origins(actual) == _inline_origins(expected)
