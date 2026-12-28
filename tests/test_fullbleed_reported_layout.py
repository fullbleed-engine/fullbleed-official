"""Measure layout, paint, and embedded resources in rendered PDFs."""
from importlib.resources import files
from io import BytesIO

from fontTools.ttLib import TTFont
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest

import fullbleed


CSS = "@page { size: 880px 180px; margin: 0 }"


def _page(pdf):
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    return page


def _image(pdf):
    doc = pdfium.PdfDocument(pdf)
    try:
        return doc[0].render(scale=4 / 3).to_pil().copy()
    finally:
        doc.close()


@pytest.mark.parametrize("icon", ["", (
    '<svg width="16" height="16" viewBox="0 0 16 16">'
    '<path fill="#fff" d="M7 1h2v6h6v2H9v6H7V9H1V7h6Z"/></svg>'
)])
def test_inline_flex_button_has_paint_and_content_width(icon):
    # White text can still be extracted when the colored box disappears.
    # Check both edges, then check the lettering on top of the background.
    markup = (
        '<div style="display:flex;gap:16px"><span>left</span>'
        '<button style="display:inline-flex;align-items:center;gap:6px;'
        'background:#3f51b5;color:#fff;border:none;padding:8px 12px">'
        f'{icon}New customer</button><span>end</span></div>'
    )
    pdf = bytes(fullbleed.PdfEngine().render_pdf(markup, CSS))
    assert "New customer" in _page(pdf).extract_text()
    image = _image(pdf)
    blue = [x for x in range(image.width) if image.getpixel((x, 4))[:3] == (63, 81, 181)]
    assert blue and 36 <= blue[0] <= 39
    assert len(blue) == pytest.approx(127 + (22 if icon else 0), abs=2)
    start = blue[0] + 12 + (22 if icon else 0)
    assert any(
        min(image.getpixel((x, y))[:3]) > 230
        for x in range(start, start + 16)
        for y in range(9, 25)
    )


def _columns(header, body, extra=""):
    def row(values, wrapped):
        return "<tr>" + "".join(
            f"<td><p>{value}</p></td>" if wrapped else f"<td>{value}</td>"
            for value in values
        ) + "</tr>"

    markup = (
        "<table>" + row(["Name", "Email", "Status"], header)
        + row(["Sanne de Vries", "a.very.long.address.1797871904919@example.com", "Active"], body)
        + "</table>"
    )
    css = CSS + """
        body { font:14px sans-serif; margin:20px; width:800px }
        table { width:100%; border-collapse:collapse }
        td { padding:10px 20px; border-bottom:1px solid #ccc }
        p { margin:0 }
    """ + extra
    pdf = bytes(fullbleed.PdfEngine().render_pdf(markup, css))
    positions = {}

    def collect(text, cm, tm, font, size):
        if text.strip():
            positions[text.strip().lower()] = tm[4] * 4 / 3

    _page(pdf).extract_text(visitor_text=collect)
    return [positions[name] for name in ("name", "email", "status")]


@pytest.mark.parametrize("header,body", [(True, True), (False, True), (True, False)])
def test_paragraph_does_not_inflate_auto_column(header, body):
    extra = "tr:first-child { text-transform:uppercase; font-size:12px }" if not body else ""
    plain = _columns(False, False, extra)
    assert _columns(header, body, extra) == pytest.approx(plain, abs=0.1)
    if not extra:
        assert plain == pytest.approx([40, 227, 730], abs=1)


def test_semibold_threshold_and_synthesis_opt_out(tmp_path):
    # Use identical outlines with distinct face weights, so changes in ink
    # must come from synthesis. No network or system fonts are involved.
    source = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle = fullbleed.AssetBundle()
    for weight in (400, 500, 600):
        alias = f"TestFace{weight}"
        path = tmp_path / (alias + ".ttf")
        with TTFont(str(source), recalcTimestamp=False) as face:
            face["OS/2"].usWeightClass = weight
            for entry in face["name"].names:
                if entry.nameID in (1, 4, 6, 16):
                    entry.string = alias.encode(entry.getEncoding())
            face.save(path)
        bundle.add_file(str(path), fullbleed.AssetKind.Font, name=alias)
    engine = fullbleed.PdfEngine()
    engine.register_bundle(bundle)

    def render(request, available=500, rule=""):
        css = CSS + "body { font:28px Probe; margin:8px }"
        for weight in (400, available):
            css += (f'@font-face {{font-family:Probe;src:local("TestFace{weight}");'
                    f'font-weight:{weight}}}')
        markup = f'<p style="margin:0;font-weight:{request};{rule}">Weight Customers</p>'
        pdf = bytes(engine.render_pdf(markup, css))
        page = _page(pdf)
        names = [ref.get_object().get("/BaseFont", "") for ref in page["/Resources"]["/Font"].values()]
        assert any(f"TestFace{available}" in name for name in names)
        assert page.extract_text().strip() == "Weight Customers"
        return _image(pdf).tobytes()

    normal = render(500)
    assert render(599) == normal
    bold = render(600)
    assert bold != normal and render(700) == bold
    assert render(600, rule="font-synthesis-weight:none") == normal
    assert render(600, rule="font-synthesis:none") == normal
    assert render(600, available=600) == normal
    assert render(700, available=600) == normal


@pytest.mark.parametrize(
    "container, item, xs, rows",
    [
        ("", "", [32, 83, 133, 206], [0, 0, 0, 0]),
        ("width:150px", "", [32, 83, 32, 105], [0, 0, 1, 1]),
        ("", "width:60px", [32, 120, 208, 296], [0, 0, 0, 0]),
        ("display:flex;width:400px", "flex:1", [32, 132, 232, 332], [0, 0, 0, 0]),
        ("display:grid;width:400px;grid-template-columns:1fr 1fr", "",
         [32, 232, 32, 232], [0, 0, 1, 1]),
    ],
)
def test_inline_flex_outer_width_and_wrapping(container, item, xs, rows):
    markup = (
        '<button class="x">one</button> <button class="x">two</button>\n'
        '<div class="x">div one</div> <div class="x">div two</div>'
    )
    if "display:" in container:
        # The layout parent can differ from the immediate DOM parent.
        markup = '<section style="display:contents">' + markup + '</section>'
    css = CSS + f"""
        body {{ font:14px sans-serif; margin:20px; {container} }}
        .x {{ display:inline-flex; background:#3f51b5; color:#fff;
              border:none; padding:8px 12px; {item} }}
    """
    pdf = bytes(fullbleed.PdfEngine().render_pdf(markup, css))
    page = _page(pdf)
    positions = {}

    def collect(text, cm, tm, font, size):
        if text.strip():
            positions[text.strip()] = (tm[4] * 4 / 3, (float(page.mediabox.height) - tm[5]) * 4 / 3)

    page.extract_text(visitor_text=collect)
    labels = ("one", "two", "div one", "div two")
    assert [positions[t][0] for t in labels] == pytest.approx(xs, abs=1)
    assert [positions[t][1] for t in labels] == pytest.approx([40 + 33 * r for r in rows], abs=1)
    if not container and not item:
        # Text positions alone would miss a background that spans the line.
        image = _image(pdf)
        painted = [image.getpixel((x, 24))[:3] == (63, 81, 181) for x in range(image.width)]
        spans = [x for x in range(1, len(painted)) if painted[x] != painted[x - 1]]
        assert spans == pytest.approx([20, 68, 71, 117, 121, 191, 194, 262], abs=1)


def test_transparent_override_reveals_the_surface_under_the_box():
    css = CSS + """
        :root { --c:#3f51b5 }
        body { font:14px sans-serif; margin:20px }
        section { background:#ffd278 }
        .a { background-color:var(--c); color:#fff; padding:8px 12px }
        .b { background-color:transparent; color:#000 }
    """
    markup = '<section><div class="a b">later rule says transparent</div></section>'
    engine = fullbleed.PdfEngine()
    pdf = bytes(engine.render_pdf(markup, css))
    assert "later rule says transparent" in _page(pdf).extract_text()
    image = _image(pdf)
    assert image.getpixel((24, 24))[:3] == (255, 210, 120)
    literal = bytes(engine.render_pdf(markup, css.replace("var(--c)", "#3f51b5")))
    assert image.tobytes() == _image(literal).tobytes()


@pytest.mark.parametrize("first, second", [
    ("color:var(--c)", "color:green"),
    ("background:var(--c)", "background-color:#ffdc01"),
    ("background:linear-gradient(90deg,var(--c),red)", "background-color:transparent"),
    ("background-image:linear-gradient(90deg,var(--c),red)", "background-image:none"),
    ("background-color:var(--c);background-image:linear-gradient(90deg,var(--c),transparent)",
     "background-color:#ffdc01"),
    ("border:4px solid; border-color:var(--c)", "border-left-color:rgba(255,0,0,.5)"),
])
def test_color_substitution_respects_other_longhands(first, second):
    css = CSS + f"""
        :root {{ --c:#3f51b5 }}
        .base {{ padding:12px; {first} }}
        .variant {{ {second} }}
    """
    markup = '<div class="base variant">Label</div>'
    engine = fullbleed.PdfEngine()

    def pixels(sheet):
        return _image(bytes(engine.render_pdf(markup, sheet))).tobytes()

    assert pixels(css) == pixels(css.replace("var(--c)", "#3f51b5"))
