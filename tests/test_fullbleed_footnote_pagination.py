"""Regression tests for footnotes in documents that span several physical pages."""

from contextlib import closing
from io import BytesIO
import re

import fullbleed
import pypdfium2 as pdfium
from pypdf import PdfReader
import pytest


CSS = """
    @page { size: 240pt 180pt; margin: 20pt;
            @footnote { border-top: 1pt solid; padding-top: 3pt }
            @bottom-center { content: counter(page) "/" counter(pages) } }
    * { font: 10pt/14pt Helvetica; margin: 0; padding: 0 }
    .note { float: footnote }
"""


def _pages(html, css, *, mixed=False):
    engine = fullbleed.PdfEngine()
    pdf = bytes(engine.render_pdf(html, css))
    assert bytes(engine.compile_pdf(html, css).render_pdf()) == pdf
    pages = PdfReader(BytesIO(pdf)).pages
    texts = [page.extract_text() for page in pages]
    # Text extraction alone also finds rows painted below the page.
    with pdfium.PdfDocument(pdf) as doc:
        assert len(pages) == len(doc)
        for i in range(len(doc)):
            with closing(doc[i]) as page, closing(page.get_textpage()) as text:
                width, height = page.get_size()
                if mixed:
                    assert (width > height) == ("Stop" in texts[i])
                for j in range(text.count_chars()):
                    if not text.get_text_range(j, 1).strip():
                        continue
                    left, bottom, right, top = text.get_charbox(j)
                    assert 0 <= left <= right <= width, (i, j, left, right)
                    assert 0 <= bottom <= top <= height, (i, j, bottom, top)
    return texts


@pytest.mark.parametrize("inline", [False, True])
def test_notes_on_early_and_later_pages(inline):
    calls = (1, 12, 21)
    rows = [
        f"R{i:03}" + (f'<span class="note">Cite{i:03}</span>' if i in calls else "")
        for i in range(1, 26)
    ]
    body = "<p>" + "<br>".join(rows) + "</p>" if inline else "".join(f"<p>{r}</p>" for r in rows)
    pages = _pages(f'<article style="padding:0 16pt"><main>{body}</main></article>', CSS)
    text = "\n".join(pages)
    assert re.findall(r"R\d{3}", text) == [f"R{i:03}" for i in range(1, 26)]
    assert re.findall(r"Cite\d{3}", text) == [f"Cite{i:03}" for i in calls]
    for i, page in enumerate(pages, 1):
        assert f"{i}/{len(pages)}" in page
        for n in calls:
            assert (f"R{n:03}" in page) == (f"Cite{n:03}" in page)


def test_footnote_before_grid_and_named_page_table():
    cards = "".join(f"<div>K{i:02}</div>" for i in range(1, 31))
    heading = "<th>Stop</th><th>Area</th>" + "".join(f"<th>M{m:02}</th>" for m in range(1, 13))
    rows = []
    for i in range(1, 37):
        area = f'<td rowspan="6">A{i // 6 + 1}</td>' if i % 6 == 1 else ""
        values = "".join(f"<td>{i * 10 + m}</td>" for m in range(1, 12))
        rows.append(f"<tr><td>R{i:02}</td>{area}{values}<td>X{i:02}</td></tr>")
    html = f"""
        <main>
          <p>Survey<span class="note">Source data</span></p>
          <section class="grid">{cards}</section>
          <section class="wide">
            <table><thead><tr>{heading}</tr></thead><tbody>{"".join(rows)}</tbody></table>
          </section>
          <p>Closing</p>
        </main>
    """
    css = """
        @page { size: 300pt 400pt; margin: 20pt;
                @bottom-center { content: counter(page) "/" counter(pages) } }
        @page wide { size: 400pt 300pt }
        * { margin: 0; padding: 0; font: 8pt/12pt Helvetica }
        .note { float: footnote }
        .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4pt }
        .grid div { height: 40pt }
        .wide { page: wide }
        table { table-layout: fixed; width: 100%; border-collapse: collapse }
        th, td { padding: 2pt 0 }
    """
    pages = _pages(html, css, mixed=True)
    assert "Source data" in pages[0] and "Closing" in pages[-1]
    for i, page in enumerate(pages, 1):
        assert f"{i}/{len(pages)}" in page
    tables = [page for page in pages if re.search(r"R\d{2}", page)]
    assert len(tables) >= 2
    assert all("Stop" in page and "M12" in page for page in tables)
    text = "\n".join(pages)
    for prefix, count in [("K", 30), ("R", 36), ("X", 36), ("A", 6)]:
        assert [int(n) for n in re.findall(prefix + r"(\d+)", text)] == list(range(1, count + 1))


def test_only_retained_notes_shrink_the_body_on_a_split_page():
    html = "".join(
        f'<p>R{i:03}<span class="note">Cite{i:03}</span></p>' if i <= 3 else f"<p>R{i:03}</p>"
        for i in range(1, 26)
    )
    css = CSS + "@page { @footnote { max-height: 29pt } }"
    pages = _pages(html, css)
    # One 14pt row plus 4pt for the rule and gap fit. The other two notes
    # are deferred, leaving eight lines of body text on the opening page.
    assert [len(re.findall(r"R\d{3}", p)) for p in pages] == [8, 0, 10, 7]
    assert [re.findall(r"Cite\d{3}", p) for p in pages] == [
        ["Cite001"], ["Cite002", "Cite003"], [], []
    ]
