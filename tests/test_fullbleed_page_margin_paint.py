from io import BytesIO
from pathlib import Path
import runpy

import fullbleed
import pypdfium2 as pdfium
import pytest
from pypdf import PdfReader


def test_managed_page_margin_paint_checks_saved_pdf_clipping(tmp_path):
    check = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'tools/smoke_page_margin_paint.py'))['check']
    result = check(tmp_path / 'page-margin-paint')
    assert len(result['cases']) == 57
    assert result['ok'], [row for row in result['cases'] if not row['ok']]


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize("reverse", [False, True])
def test_overlapping_page_margin_boxes_paint_clockwise(compiled, reverse):
    # Both 120pt boxes extend into the middle of a 160pt edge. The right
    # box wins at the top and the left box wins at the bottom.
    rules = [
        f"@{edge}-{side} {{ content:'X'; width:120pt; background:{color} }}"
        for edge in ("top", "bottom")
        for side, color in (("left", "#0000ff"), ("right", "#00ff00"))
    ]
    if reverse:
        rules.reverse()
    css = "@page { size:200pt 150pt; margin:28pt 20pt; " + "".join(rules) + " }"
    # A later declaration should still win within the same box.
    css += "@page { @top-right { background:#ff0000 } }"
    html = "<p>Body</p>"
    engine = fullbleed.PdfEngine()
    pdf = engine.compile_pdf(html, css).render_pdf() if compiled else engine.render_pdf(html, css)
    with pdfium.PdfDocument(bytes(pdf)) as doc:
        assert len(doc) == 1
        page = doc[0]
        try:
            bitmap = page.render(scale=1)
            try:
                image = bitmap.to_pil().convert("RGB")
            finally:
                bitmap.close()
        finally:
            page.close()

    blue, green, red = (0, 0, 255), (0, 255, 0), (255, 0, 0)
    assert [image.getpixel((x, 4)) for x in (40, 100, 160)] == [blue, red, red]
    assert [image.getpixel((x, 145)) for x in (40, 100, 160)] == [blue, blue, green]


@pytest.mark.parametrize("compiled", [False, True])
@pytest.mark.parametrize(
    ("content", "style", "visible"),
    [
        ("Final", "", True),
        ("", "", False),
        ("Clipped", "height:0; overflow:hidden", False),
    ],
)
def test_last_running_heading_updates_both_margin_values(compiled, content, style, visible):
    html = (
        '<h2 data-title="Alpha">First</h2><p>Introduction</p>'
        f'<h2 class="last" data-title="Beta">{content}</h2>'
        '<p>Body</p><p class="next">More</p>'
    )
    css = """
        @page {
            size: 240pt 160pt; margin: 32pt 0;
            @top-left { content: string(section, last) }
            @top-right { content: element(head, last) }
        }
        * { margin: 0; padding: 0 }
        h2 { position: running(head); string-set: section attr(data-title);
             width: 84pt; font: 10pt/16pt Helvetica }
        .next { break-before: page }
    """ + ".last {" + style + "}"
    engine = fullbleed.PdfEngine()
    pdf = engine.compile_pdf(html, css).render_pdf() if compiled else engine.render_pdf(html, css)
    pages = PdfReader(BytesIO(bytes(pdf))).pages
    assert len(pages) == 2
    for page in pages:
        text = page.extract_text()
        assert text.count("Beta") == 1
        assert "Alpha" not in text and "First" not in text and "Clipped" not in text
        assert text.count("Final") == int(visible)
