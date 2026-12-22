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
