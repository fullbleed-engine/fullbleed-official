"""Check element-specific CSS layout in the saved PDF with independent readers."""

from io import BytesIO

import fullbleed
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
