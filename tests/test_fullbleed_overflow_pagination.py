"""Clipped auto-height content must remain visible across physical PDF pages."""

from collections import Counter
from contextlib import closing
from io import BytesIO
import re

import fullbleed
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


def _assert_glyphs_inside_pages(pdf):
    document = pdfium.PdfDocument(pdf)
    try:
        for page_number in range(len(document)):
            page = document[page_number]
            text = page.get_textpage()
            try:
                width, height = page.get_size()
                for index in range(text.count_chars()):
                    if not text.get_text_range(index, 1).strip():
                        continue
                    left, bottom, right, top = text.get_charbox(index)
                    assert left >= -0.1 and bottom >= -0.1, (page_number, index, left, bottom)
                    assert right <= width + 0.1 and top <= height + 0.1, (page_number, index, right, top)
            finally:
                text.close()
                page.close()
    finally:
        document.close()


@pytest.mark.parametrize("overflow", ["hidden", "clip", "hidden visible", "visible hidden", "auto", "scroll"])
def test_auto_height_clipped_table_paginates_without_losing_rows(overflow):
    rows = "".join(f"<tr><td>ROW-{i:03}</td><td>Finding details</td></tr>" for i in range(1, 81))
    html = f"<h1>Report</h1><table><thead><tr><th>Record</th><th>Details</th></tr></thead><tbody>{rows}</tbody></table>"
    css = f"""
        @page {{ size: A5; margin: 15mm; }}
        body {{ font: 12pt Helvetica; }}
        table {{ width: 100%; border-collapse: separate; border-spacing: 0;
                 border: 1pt solid black; border-radius: 5pt; overflow: {overflow}; }}
        td, th {{ padding: 6pt; border-bottom: 0.5pt solid #999; }}
    """
    engine = fullbleed.PdfEngine()
    pdf = engine.render_pdf(html, css)
    reader = PdfReader(BytesIO(pdf))
    assert len(reader.pages) > 2
    texts = [page.extract_text() for page in reader.pages]
    markers = re.findall(r"ROW-\s*(\d{3})", "\n".join(texts))
    assert Counter(markers) == Counter(f"{i:03}" for i in range(1, 81))
    for text in texts:
        if "ROW-" in text:
            assert "Record" in text and "Details" in text
    _assert_glyphs_inside_pages(pdf)
    assert engine.render_pdf(html, css) == pdf


@pytest.mark.parametrize("height, pages", [("", 2), ("height: 120pt;", 1)])
def test_auto_height_clipping_honors_descendant_breaks_but_fixed_viewport_does_not(height, pages):
    html = '<div class="box"><p>BEFORE</p><p class="next">AFTER</p></div>'
    css = """
        @page { size: A5; margin: 15mm; }
        body { font: 12pt Helvetica; }
        p { height: 60pt; margin: 0; }
        .next { break-before: page; }
    """ + f".box {{ overflow: hidden; {height} }}"
    pdf = fullbleed.PdfEngine().render_pdf(html, css)
    reader = PdfReader(BytesIO(pdf))
    assert len(reader.pages) == pages
    texts = [page.extract_text() for page in reader.pages]
    assert "BEFORE" in texts[0] and "AFTER" in texts[-1]
    if pages == 2:
        assert "AFTER" not in texts[0] and "BEFORE" not in texts[1]
    _assert_glyphs_inside_pages(pdf)


@pytest.mark.parametrize("display", ["inline", "compact"])
@pytest.mark.parametrize(
    "limit, expected",
    [
        ("", [(1, 2, 3)]),
        ("max-height: 20pt", [(1, 2), (3,)]),
        ("max-height: 19pt", [(), (1, 2, 3)]),
    ],
)
def test_footnote_rows_fit_the_print_area_and_continue_in_order(display, limit, expected):
    notes = ("1. First article", "2. Other source", "3. Last reference")
    html = (
        "<p>Cite<span>First article</span>Here<span>Other source</span>"
        "End<span>Last reference</span></p>"
    )
    # A 16pt row, the 1pt rule and 3pt of padding fit exactly at 20pt.
    css = f"""
        @page {{ size: 210pt 170pt; margin: 10pt;
                 @footnote {{ border-top: 1pt solid; padding-top: 3pt; {limit} }} }}
        html {{ font-family: Helvetica; font-size: 12pt; line-height: 16pt; }}
        * {{ margin: 0; }}
        span {{ float: footnote; }}
        span {{ footnote-display: {display}; }}
    """
    engine = fullbleed.PdfEngine()
    pdf = engine.render_pdf(html, css)
    assert pdf == engine.render_pdf(html, css)
    pages = PdfReader(BytesIO(pdf)).pages
    assert len(pages) == len(expected)
    for page, numbers in zip(pages, expected):
        text = page.extract_text()
        for number, note in enumerate(notes, start=1):
            assert text.count(note) == int(number in numbers)
        positions = [text.index(notes[i - 1]) for i in numbers]
        assert positions == sorted(positions)
    # A PDF text extractor can read words drawn entirely outside the clip.
    _assert_glyphs_inside_pages(pdf)


@pytest.mark.parametrize("display", ["inline", "compact"])
@pytest.mark.parametrize(
    "width, margin, shared",
    [(180, "0", True), (210, "0.5em", True), (180, "0.5em", False)],
)
def test_inline_note_margins_count_toward_wrapping(display, width, margin, shared):
    html = "<p>Cite<span>First article</span>Here<span>Other source</span></p>"
    css = f"""
        @page {{ size: {width}pt 170pt; margin: 10pt; }}
        html {{ font-family: Helvetica; font-size: 12pt; line-height: 16pt; }}
        * {{ margin: 0; }}
        span {{ float: footnote; footnote-display: {display}; margin-right: {margin}; }}
    """
    pdf = fullbleed.PdfEngine().render_pdf(html, css)
    with pdfium.PdfDocument(pdf) as doc:
        assert len(doc) == 1
        with closing(doc[0]) as page, closing(page.get_textpage()) as text:
            def bounds(note):
                with closing(text.search(note)) as search:
                    start, count = search.get_next()
                    return text.get_charbox(start), text.get_charbox(start + count - 1)

            first, end = bounds("1. First article")
            second, _ = bounds("2. Other source")
            if shared:
                assert second[1] == pytest.approx(first[1], abs=1)
                gap = second[0] - end[2]
                if margin == "0":
                    assert 0 <= gap < 2
                else:
                    assert 6 <= gap < 8
            else:
                # Both texts fit at 160pt only if the half-em margin is omitted.
                assert first[1] - second[1] == pytest.approx(16, abs=1)
                assert second[0] == pytest.approx(first[0], abs=1)


def test_wrapped_footnotes_move_the_call_line_and_keep_the_previous_line():
    html = (
        "<div class='lead'>Start</div><p>Keep<br>Here<span>First article</span>"
        "More<span>Other source</span>Last<span>Last reference</span></p>"
    )
    css = """
        @page { size: 210pt 170pt; margin: 10pt;
                @footnote { border-top: 1pt solid; padding-top: 3pt; } }
        html { font: 12pt/16pt Helvetica; }
        * { margin: 0; }
        .lead { height: 94pt; }
        span { float: footnote; footnote-display: inline; }
        span { footnote-policy: line; }
    """
    # The remaining 56pt could fit both lines with a single 20pt note area.
    # With two note rows the call line needs a fresh page.
    pdf = fullbleed.PdfEngine().render_pdf(html, css)
    first, second = [page.extract_text() for page in PdfReader(BytesIO(pdf)).pages]
    assert first.split() == ["Start", "Keep"]
    assert "Keep" not in second
    for text in ("Here", "More", "Last reference", "First article", "Other source"):
        assert second.count(text) == 1
    _assert_glyphs_inside_pages(pdf)


def test_auto_height_clipping_keeps_preceding_line_when_footnote_call_moves():
    html = """<div class="lead"></div><section class="clip">
        <p>First line stays here<br>Second line has notes<span class="fn">first note</span><span class="fn">second note</span></p>
    </section>"""
    css = """
        @page { size: 192px 136px; margin: 8px;
                @footnote { border-top: 8px solid #111; padding-top: 8px; } }
        html { font-family: Helvetica; font-size: 12px; line-height: 20px; }
        * { margin: 0; box-sizing: border-box; }
        .lead { width: 176px; height: 72px; }
        p { width: 176px; line-height: 20px; }
        .clip { overflow: hidden; }
        .fn { float: footnote; footnote-display: inline; footnote-policy: line; }
    """
    pdf = fullbleed.PdfEngine().render_pdf(html, css)
    reader = PdfReader(BytesIO(pdf))
    assert len(reader.pages) == 2
    first, second = [page.extract_text() for page in reader.pages]
    assert "First line stays here" in first and "Second line has notes" not in first
    assert "First line stays here" not in second and "Second line has notes" in second
    assert "first note" in second and "second note" in second
    _assert_glyphs_inside_pages(pdf)
