"""Shared PdfEngine calls must own their input, output and configuration lifetime."""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from importlib.resources import files
from io import BytesIO
from threading import Barrier, Event

import pytest
from pypdf import PdfReader

import fullbleed


def _engine():
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    return fullbleed.PdfEngine(
        font_files=[str(font)],
        document_title="Shipping list",
        document_timestamp="2026-12-25T00:00:00Z",
    )


def _report(order):
    rows = "".join(
        f"<tr><td>Order-{order}-{row:03}</td><td>Shipping line {row}</td>"
        f"<td>{row + 2}.00</td></tr>"
        for row in range(120)
    )
    html = (
        f"<main><h1>Order {order}</h1><table><thead><tr><th>Reference</th>"
        f"<th>Description</th><th>Cost</th></tr></thead><tbody>{rows}</tbody></table></main>"
    )
    css = """
        @page { size: A4; margin: 20mm; @bottom-center { content: counter(page) " / " counter(pages) } }
        body { font: 11pt Inter }
        table { width: 100%; border-collapse: collapse }
        th, td { padding: 5pt; border-bottom: 1px solid #ddd; text-align: left }
        th { color: white; background: #184e42 }
    """
    return html, css + "h1 { color: " + ("#154", "#741", "#274", "#65a")[order] + " }"


def test_shared_engine_four_distinct_reports_match_serial_pdfs(tmp_path):
    reports = [_report(i) for i in range(4)]
    reference = _engine()
    expected = [reference.render_pdf(*report) for report in reports]
    engine = _engine()
    ready = Barrier(4, timeout=30)

    def render(report):
        ready.wait()
        return engine.render_pdf(*report)

    with ThreadPoolExecutor(max_workers=4) as pool:
        actual = list(pool.map(render, reports))

    for order, pdf in enumerate(actual):
        (tmp_path / f"order-{order}.pdf").write_bytes(pdf)
        assert pdf == expected[order]
        pages = PdfReader(BytesIO(pdf)).pages
        assert len(pages) > 1
        text = "\n".join(page.extract_text() for page in pages)
        for row in range(120):
            assert text.count(f"Order-{order}-{row:03}") == 1
        for other in set(range(4)) - {order}:
            assert f"Order-{other}-" not in text


def test_shared_engine_readers_exclude_configuration_changes():
    engine = _engine()
    html = "<h1>First shipment</h1>"
    css = "h1 { color: #184e42 }"
    expected = engine.render_pdf_batch([html], css)
    entered = Event()
    resume = Event()

    # The native dispatcher acquires the engine before it consumes an iterable.
    # Pause inside that call to guarantee overlap even on single-core runners.
    def pending():
        entered.set()
        assert resume.wait(timeout=60)
        yield html

    with ThreadPoolExecutor(max_workers=1) as pool:
        batch = pool.submit(engine.render_pdf_batch, pending(), css)
        try:
            assert entered.wait(timeout=30)
            assert engine.document_title == "Shipping list"
            assert engine.compile_pdf(html, css).render_pdf() == engine.render_pdf(html, css)
            assert engine.render_image_pages(html, css, dpi=36)[0].startswith(b"\x89PNG")
            with pytest.raises(RuntimeError, match="already in use"):
                engine.document_title = "Changed"
            with pytest.raises(RuntimeError, match="already in use"):
                engine.register_bundle(fullbleed.AssetBundle())
            assert engine.document_title == "Shipping list"
        finally:
            resume.set()
        assert batch.result(timeout=30) == expected

    engine.document_title = "Next shipment"
    assert engine.document_title == "Next shipment"


def test_shared_engine_releases_reader_on_conversion_error():
    engine = _engine()

    def broken():
        yield "<p>First</p>"
        raise ValueError("Missing shipment")

    with pytest.raises(ValueError, match="Missing shipment"):
        engine.render_pdf_batch(broken(), "")
    engine.document_title = "Recovered"
    assert engine.render_pdf("<p>Ready</p>", "").startswith(b"%PDF-")
