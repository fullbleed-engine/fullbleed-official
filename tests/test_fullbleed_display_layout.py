"""Check element-specific CSS layout in the saved PDF with independent readers."""

from io import BytesIO

import fullbleed
from PIL import Image
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


def render_positions(html, css, labels):
    data = bytes(fullbleed.PdfEngine().render_pdf(html, """
        @page { size: 400pt 200pt; margin: 10pt }
        body, ul, ol, li { margin: 0; padding: 0; font: 14pt/20pt Helvetica }
    """ + css))
    reader = PdfReader(BytesIO(data))
    assert len(reader.pages) == 1
    positions = {}
    with pdfium.PdfDocument(data) as doc:
        text = doc[0].get_textpage()
        for label in labels:
            match = text.search(label).get_next()
            assert match is not None, label
            positions[label] = text.get_charbox(match[0])[:2]
    return reader.pages[0], positions


@pytest.mark.parametrize("tag", ["ul", "ol"])
@pytest.mark.parametrize("display", ["flex", "grid", "inline-flex", "inline-grid"])
def test_list_items_participate_in_the_selected_layout(tag, display):
    html = f"""<{tag}>
        <li>Item1</li><li style="display:none">Missing</li>
        <li style="order:-1">Item2</li>
        <li>Item3</li>
    </{tag}>"""
    css = f"""
        {tag} {{ display: {display}; list-style: none; gap: 12pt;
                 grid-template-columns: 60pt 60pt 60pt }}
        li {{ width: 60pt }}
    """
    page, pos = render_positions(html, css, ["Item1", "Item2", "Item3"])
    assert "Missing" not in page.extract_text()
    x, y = pos["Item2"]
    assert pos["Item1"] == pytest.approx((x + 72, y), abs=0.5)
    assert pos["Item3"] == pytest.approx((x + 144, y), abs=0.5)


@pytest.mark.parametrize("href", [False, True])
def test_inline_block_anchor_keeps_block_child_in_line(href):
    def button(n):
        attr = f' href="https://example.org/{n}"' if href else ""
        return f'<a{attr}><div>Open{n}</div></a>'

    _, pos = render_positions(
        button(1) + button(2),
        "a { display: inline-block } div { padding: 4pt 8pt; background: #ddd }",
        ["Open1", "Open2"],
    )
    x, y = pos["Open1"]
    x2, y2 = pos["Open2"]
    assert y == pytest.approx(y2, abs=0.1)
    assert 40 < x2 - x < 80


@pytest.mark.parametrize("display", ["inline", "inline-block"])
def test_text_anchor_uses_the_same_line_as_a_span(display):
    labels = ["Before", "Open", "After"]
    css = f"a, span {{ display: {display}; color: #125 }} p {{ margin: 0 }}"
    _, control = render_positions("<p>Before <span>Open</span> After</p>", css, labels)
    _, actual = render_positions('<p>Before <a href="/">Open</a> After</p>', css, labels)
    for label in labels:
        assert actual[label] == pytest.approx(control[label], abs=0.1)


@pytest.mark.parametrize("display", ["flex", "inline-flex"])
@pytest.mark.parametrize("wrapper", [
    "{}",
    "<div><div>{}</div></div>",
    '<a href="https://example.org/order"><div>{}</div></a>',
])
def test_nested_button_group_fits_its_content_at_the_row_end(display, wrapper):
    button = wrapper.format(f'<span style="display:{display}">Open</span>')
    _, pos = render_positions(
        f'<div class="row"><span>Title</span><div class="group">{button}</div></div>',
        ".row { display:flex; justify-content:space-between } .group { flex:none }",
        ["Title", "Open"],
    )
    left, y = pos["Title"]
    right, button_y = pos["Open"]
    assert left == pytest.approx(10, abs=2)
    assert 345 < right < 368
    assert button_y == pytest.approx(y, abs=1)


@pytest.mark.parametrize("tag", ["div", "span"])
@pytest.mark.parametrize("display", ["flex", "inline-flex", "grid", "inline-grid"])
def test_list_item_uses_its_own_layout_for_icons_and_labels(display, tag):
    # PDFium returns ink bounds. Compare the same initial glyph in all
    # three positions so its side bearing cancels out.
    _, pos = render_positions(
        f'<div>Indent</div><ul><li><{tag}>Icon</{tag}><{tag}>Item</{tag}></li></ul>',
        f"li {{ display:{display}; gap:12pt; grid-template-columns:40pt 90pt; padding:0 4pt }}"
        "li > :first-child { width:40pt }",
        ["Indent", "Icon", "Item"],
    )
    icon_x, icon_y = pos["Icon"]
    assert icon_x == pytest.approx(pos["Indent"][0] + 4, abs=0.5)
    assert pos["Item"] == pytest.approx((icon_x + 52, icon_y), abs=0.5)


@pytest.mark.parametrize("size", ["width:40pt", "flex:0 0 40pt"])
def test_inline_flex_item_keeps_its_main_size_before_the_gap(size):
    _, pos = render_positions(
        '<div class="row"><span>Icon</span><span>Item</span></div>',
        f".row {{ display:flex; gap:12pt }} .row > :first-child {{ {size} }}",
        ["Icon", "Item"],
    )
    x, y = pos["Icon"]
    assert pos["Item"] == pytest.approx((x + 52, y), abs=0.5)


@pytest.mark.parametrize("display", ["flex", "inline-flex"])
def test_paragraph_icon_and_label_keep_the_same_line(display):
    # Paragraphs with SVGs can use the inline path even inside a flex header.
    _, pos = render_positions(
        '<header><p><svg width="16" height="16" viewBox="0 0 16 16">'
        '<rect width="16" height="16"/></svg><span>Label</span></p></header>',
        f"header {{ display:flex }} p {{ display:{display}; margin:0 }}",
        ["Label"],
    )
    # A 16 px icon occupies 12 pt. Compare the same glyph in a plain line.
    _, plain = render_positions("<p>Label</p>", "p { margin:0 }", ["Label"])
    x, y = plain["Label"]
    assert pos["Label"] == pytest.approx((x + 12, y), abs=0.5)


def test_intrinsic_block_width_only_ignores_percentages_during_measurement():
    html = """
        <header><span>Title</span><div><section style="width:100%">New</section></div></header>
        <header><span>Title</span><div><section>New</section></div></header>
        <header><span>Title</span><div style="width:120pt"><section style="width:50%">New</section></div></header>
    """
    css = """
        @page { size:400pt 100pt; margin:0 }
        body { margin:0; font:14pt/20pt Helvetica }
        header { display:flex; justify-content:space-between }
        div { flex:none }
        section { background:#3366cc; color:white }
    """
    data = bytes(fullbleed.PdfEngine().render_pdf(html, css))
    with pdfium.PdfDocument(data) as doc:
        assert len(doc) == 1
        page = doc[0]
        text = page.get_textpage()
        search = text.search("New")
        xs = [text.get_charbox(search.get_next()[0])[0] for _ in range(3)]
        assert 360 < xs[0] < 380
        assert xs[0] == pytest.approx(xs[1], abs=0.1)
        assert xs[2] == pytest.approx(280, abs=2)
        image = page.render(scale=1).to_pil().convert("RGB")
        blue = (51, 102, 204)
        # The automatic group reaches the page edge. In the definite group
        # the same percentage calculation uses the final containing block.
        assert image.getpixel((399, 2)) == blue
        assert image.getpixel((339, 42)) == blue
        assert image.getpixel((340, 42)) != blue


def test_intrinsic_block_heights_stack_and_preserve_explicit_zero():
    labels = ["Line1", "Line2", "Line3", "Line4", "Line5"]
    heights = ["fit-content", "max-content", "min-content", "auto"]
    html = "".join(
        f'<div style="height:{height}">{label}</div>'
        for label, height in zip(labels[:-1], heights)
    )
    html += '<div style="height:0"><div style="height:15pt"></div></div><div>Line5</div>'
    _, pos = render_positions(html, "body { line-height:24pt }", labels)
    top = pos["Line1"][1]
    assert [top - pos[label][1] for label in labels] == pytest.approx(
        [0, 24, 48, 72, 96], abs=0.1
    )


def test_only_in_flow_children_size_an_inline_flex_field():
    engine = fullbleed.PdfEngine()
    css = """
        @page { size:600px 200px; margin:0 }
        body { margin:0; font:16px sans-serif }
        .bar { width:200px; height:60px; background:#3f51b5 }
        .row { display:flex; align-items:center }
        .grow { flex:1 1 100% }
        .label { flex-shrink:0 }
        .field { position:relative; display:inline-flex; flex-shrink:0 }
        .overlay { position:absolute; bottom:0; left:0; width:100%; opacity:0 }
    """

    def render(child, *, visible=False):
        html = (
            '<div class="bar"></div><div class="row"><div class="grow"></div>'
            '<p class="label">Rows per page</p><div class="field">'
            f'<span>10</span>{child}</div></div>'
        )
        data = bytes(engine.render_pdf(html, css))
        with pdfium.PdfDocument(data) as doc:
            assert len(doc) == 1
            page = doc[0]
            text = page.get_textpage()
            positions = []
            for label in ["Rows", "10"]:
                hit = text.search(label).get_next()
                assert hit is not None
                positions.append(text.get_charbox(hit[0])[0])
            pdf = page.render(scale=4 / 3).to_pil().convert("RGB")
        preview, = engine.render_image_pages(html, css, 96)
        with Image.open(BytesIO(preview)) as image:
            for frame in (image, pdf):
                assert frame.size == (600, 200)
                assert frame.getpixel((199, 4))[:3] == (63, 81, 181)
                assert frame.getpixel((200, 4))[:3] != (63, 81, 181)
                if visible:
                    assert frame.getpixel((590, 75))[:3] == (238, 85, 51)
        return positions

    # A native input can overlay a select without changing the page scale
    # or displacing the label at the right end of the row.
    control = render("")
    assert 310 < control[0] < control[1] < 450
    for child in (
        '<input class="overlay">',
        '<div class="overlay" style="height:10px"></div>',
        '<div class="overlay" style="position:fixed;height:10px"></div>',
    ):
        assert render(child) == pytest.approx(control, abs=0.1)

    visible = '<div class="overlay" style="height:10px;background:#e53;opacity:1"></div>'
    assert render(visible, visible=True) == pytest.approx(control, abs=0.1)

    # A transparent in-flow child still takes up space. PDF positions use points.
    relative = '<div class="overlay" style="position:relative;width:70px;height:10px"></div>'
    assert render(relative) == pytest.approx([x - 70 * 72 / 96 for x in control], abs=0.1)

    # An absolute child between two spans creates no additional gap.
    css += ".field { gap:14px }"
    unit = "<span>px</span>"
    between = '<div class="overlay" style="width:30px;height:10px"></div>'
    assert render(between + unit) == pytest.approx(render(unit), abs=0.1)


@pytest.mark.parametrize("effect", ["opacity:0", "opacity:0.5", "isolation:isolate"])
def test_clipped_effects_do_not_shrink_the_pdf_or_preview(effect):
    engine = fullbleed.PdfEngine()
    html = '<div class="bar"></div><div class="frame"><div class="ink"></div></div>'
    css = f"""
        @page {{ size:600px 200px; margin:0 }}
        body {{ margin:0 }}
        .bar {{ width:200px; height:60px; background:#3f51b5 }}
        .frame {{ margin-left:540px; width:60px; height:50px }}
        .ink {{ width:120px; height:20px; background:#e53; {effect} }}
    """
    # A form used to paint the effect must respect the enclosing horizontal
    # clip. Clipping only the vertical axis leaves genuine horizontal overflow.
    for overflow, edge in (("hidden", 200), ("clip visible", 200), ("visible clip", 182)):
        rules = css + f".frame {{ overflow:{overflow} }}"
        with pdfium.PdfDocument(bytes(engine.render_pdf(html, rules))) as doc:
            assert len(doc) == 1
            pdf = doc[0].render(scale=96 / 72).to_pil().convert("RGB")
        preview, = engine.render_image_pages(html, rules, 96)
        with Image.open(BytesIO(preview)) as image:
            for frame in (pdf, image):
                assert frame.size == (600, 200)
                assert frame.getpixel((edge - 2, 4))[:3] == (63, 81, 181)
                assert frame.getpixel((edge + 1, 4))[:3] != (63, 81, 181)


def test_nested_flex_inputs_do_not_shrink_the_pdf_or_preview():
    engine = fullbleed.PdfEngine()
    html = """<!doctype html><html><body style="margin:0">
        <div style="width:900px;background:#cde">
          <div style="display:flex">
            <p>Rows per page</p>
            <div style="display:inline-flex"><div style="width:100%">10</div><input style="width:100%"></div>
          </div>
        </div>
    </body></html>"""
    css = "@page { size: 1280px 800px; margin: 0 }"

    def check_edge(image):
        assert image.size == (1280, 800)
        # At 96 dpi one CSS pixel is one image pixel. Check the last
        # column of the row and the first column of the page beyond it.
        assert image.getpixel((899, 5))[:3] == (204, 221, 238)
        assert image.getpixel((900, 5))[:3] != (204, 221, 238)

    preview, = engine.render_image_pages(html, css, 96)
    with Image.open(BytesIO(preview)) as image:
        check_edge(image)
    with pdfium.PdfDocument(bytes(engine.render_pdf(html, css))) as doc:
        assert len(doc) == 1
        check_edge(doc[0].render(scale=96 / 72).to_pil())


def test_static_light_dark_print_matches_explicit_light_colors():
    engine = fullbleed.PdfEngine()
    html = "<p>Layer one</p><p class='fallback'>Layer two</p>"
    css = """
        @page { size: 400px 260px; margin: 0 }
        :root { color-scheme: light dark }
        p { font-size: 24px; color: INK; background-color: PAPER }
        .fallback { color: blue; color: INK }
    """

    def render(ink, paper):
        rules = css.replace("INK", ink).replace("PAPER", paper)
        images = engine.render_image_pages(html, rules, 96)
        assert len(images) == 1
        return bytes(images[0])

    assert render("light-dark(#c00, #0c0)", "light-dark(rgb(245, 245, 245), black)") == render(
        "#c00", "#f5f5f5"
    )
