"""Exercise named string selection on the pages of the saved PDF."""

from io import BytesIO

import fullbleed
import pytest
from pypdf import PdfReader


def _pages(html, compiled, position="first-except", extra=""):
    css = """
        @page { size: 280pt 158pt; margin: 24pt 8pt;
                @top-center { content: string(title, POSITION) } }
        * { margin: 0; padding: 0; font: 10pt/14pt Helvetica; box-sizing: border-box }
        [data-part] { string-set: title attr(data-part) }
        .next { break-before: page }
    """.replace("POSITION", position) + extra
    engine = fullbleed.PdfEngine()
    pdf = engine.compile_pdf(html, css).render_pdf() if compiled else engine.render_pdf(html, css)
    return [page.extract_text() for page in PdfReader(BytesIO(bytes(pdf))).pages]


def _lines(count):
    return "".join(f"<p>Line {n:02}</p>" for n in range(1, count + 1))


@pytest.mark.parametrize("compiled", [False, True])
def test_first_except_hides_only_the_opening_page_of_each_section(compiled):
    # These are two separate assignments, even though the values match.
    pages = _pages(
        f'<section data-part="North">{_lines(9)}</section>'
        f'<section class="next" data-part="North">{_lines(10)}</section>',
        compiled,
    )
    assert [page.count("North") for page in pages] == [0, 1, 0, 1]
    assert sum(page.count("Line ") for page in pages) == 19


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize("position", ["first", "last", "first-except"])
def test_continuation_preserves_the_latest_nested_title(compiled, position):
    pages = _pages(
        f'<article data-part="Outer">{_lines(3)}'
        f'<h2 data-part="Inner">Change</h2>{_lines(17)}</article>',
        compiled,
        position,
    )
    assert len(pages) == 3 and "Change" in pages[0]
    assert pages[0].count("Outer") == int(position == "first")
    assert pages[0].count("Inner") == int(position == "last")
    for page in pages[1:]:
        assert page.count("Inner") == 1 and "Outer" not in page


@pytest.mark.parametrize("compiled", [False, True])
def test_grid_continuation_does_not_repeat_string_set(compiled):
    pages = _pages(
        f'<div class="grid"><article data-part="North">{_lines(10)}</article>'
        '<aside>Side</aside></div>',
        compiled,
        extra=".grid { display: grid; grid-template-columns: 1fr 1fr }",
    )
    assert [page.count("North") for page in pages] == [0, 1]
    assert "Line 01" in pages[0] and "Line 10" in pages[1]


@pytest.mark.parametrize("compiled", [False, True])
def test_footnote_call_moved_to_a_new_page_keeps_the_section_title(compiled):
    pages = _pages(
        '<div style="height:75pt">Intro</div><p data-part="North">Keep<br>'
        'Move<span>first note</span><span>second note</span></p>',
        compiled,
        extra="""
            @page { @footnote { border-top: 6pt solid; padding-top: 6pt } }
            span { float: footnote; footnote-display: inline; footnote-policy: line }
        """,
    )
    assert len(pages) == 2 and "Keep" in pages[0] and "Move" in pages[1]
    assert "first note" in pages[1] and "second note" in pages[1]
    assert [page.count("North") for page in pages] == [0, 1]


@pytest.mark.parametrize("compiled", [False, True])
def test_start_uses_the_entry_value_unless_a_section_opens_the_page(compiled):
    pages = _pages(
        '<p>Before</p><h2 data-part="Alpha">One</h2>'
        '<p class="next">Continued</p><h2 data-part="Beta">Two</h2>'
        '<h2 class="next" data-part="Gamma">Three</h2><p class="next">End</p>',
        compiled,
        "start",
    )
    assert len(pages) == 4
    assert [[title for title in ("Alpha", "Beta", "Gamma") if title in page] for page in pages] == [
        [], ["Alpha"], ["Gamma"], ["Gamma"]
    ]


@pytest.mark.parametrize("compiled", [False, True])
def test_fixed_backdrop_does_not_displace_the_opening_heading(compiled):
    pages = _pages(
        '<div class="mark">Watermark</div><h2 data-part="Alpha">One</h2>'
        '<h2 class="next" data-part="Beta">Two</h2>',
        compiled,
        "start",
        ".mark { position: fixed; z-index: -1 }",
    )
    assert len(pages) == 2 and all("Watermark" in page for page in pages)
    assert "Alpha" in pages[0] and "Beta" in pages[1] and "Alpha" not in pages[1]


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize("before", ["", "<p>Intro</p>"])
def test_start_shares_the_page_boundary_with_nested_opacity_groups(compiled, before):
    pages = _pages(
        f'<article><section>{before}<h2 data-part="Alpha">One</h2></section></article>'
        '<p class="next">More</p>',
        compiled,
        "start",
        "article { opacity: 0.8 } section { opacity: 0.75 }",
    )
    assert [page.count("Alpha") for page in pages] == [int(not before), 1]


@pytest.mark.parametrize("compiled", [False, True])
def test_start_selects_a_running_element_and_its_string_together(compiled):
    pages = _pages(
        '<header data-part="Alpha">First</header><p>Intro</p>'
        '<header class="next" data-part="Beta">Second</header><p>Body</p>'
        '<p class="next">More</p>',
        compiled,
        "start",
        """
            @page { @bottom-left { content: element(head, start) } }
            header { position: running(head); width: 80pt; height: 16pt }
        """,
    )
    assert len(pages) == 3 and "Alpha" in pages[0] and "First" in pages[0]
    for page in pages[1:]:
        assert "Beta" in page and "Second" in page
        assert "Alpha" not in page and "First" not in page
