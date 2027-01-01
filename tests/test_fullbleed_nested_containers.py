"""Exercise deep template wrappers through the installed renderer."""

from io import BytesIO

from pypdf import PdfReader
import pypdfium2 as pdfium

from fullbleed import isolated


def _pages(content, depth):
    html = "<div>" * depth + content + "</div>" * depth
    css = "@page { size: A4; margin: 12mm; } div, p { margin: 0; padding: 0; }"
    # Bound the old exponential traversal without asserting a machine speed.
    data = isolated.render_pdf(html, css, timeout=20)
    pages = PdfReader(BytesIO(data)).pages
    with pdfium.PdfDocument(data) as document:
        return [
            (" ".join(page.extract_text().split()), document[index].render().to_pil().tobytes())
            for index, page in enumerate(pages)
        ]


def test_nested_wrappers_preserve_forced_page_break():
    content = '<p>Invoice 042</p><p style="break-before: page">Packing slip 042</p>'
    expected = _pages(content, 1)
    assert [text for text, _ in expected] == ["Invoice 042", "Packing slip 042"]
    assert _pages(content, 30) == expected


def test_nested_wrappers_preserve_sibling_margins():
    content = (
        '<p style="margin-bottom: 18pt">Order</p>'
        '<div style="margin-top: 12pt"><p style="margin-top: 24pt">Delivery</p></div>'
        '<p style="margin-top: 6pt">Receipt</p>'
    )
    expected = _pages(content, 1)
    assert [text for text, _ in expected] == ["Order Delivery Receipt"]
    assert _pages(content, 30) == expected
