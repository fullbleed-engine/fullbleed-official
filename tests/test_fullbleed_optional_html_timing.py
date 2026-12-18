"""Optional timing must preserve both the document and the span names."""

import json
import math
from importlib.resources import files

import fullbleed


def test_optional_html_timing_records_text_and_table_work(tmp_path):
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    opts = {"font_files": [str(font)], "document_timestamp": "2026-11-03T00:00:00Z"}
    html = (
        "<p>Transfer</p>"
        "<table><tbody><tr><td>Item</td><td>Quantity</td></tr>"
        "<tr><td>Envelope</td><td>32</td></tr></tbody></table>"
    )
    css = "body { font: 10pt Inter } table { width: 100% }"
    path = tmp_path / "performance.jsonl"
    plain = bytes(fullbleed.PdfEngine(**opts).render_pdf(html, css))
    logged = fullbleed.PdfEngine(**opts, perf_out=str(path))
    output = bytes(logged.render_pdf(html, css))
    assert output == plain
    rows = [json.loads(line) for line in path.read_text(encoding="utf8").splitlines()]
    spans = [row for row in rows if row.get("type") == "perf.span"]
    names = {row["name"] for row in spans}
    assert {
        "story.text.extract",
        "story.element_info",
        "story.table",
        "story.table.row_info",
        "story.table.row_style",
        "story.table.cell_info",
        "story.table.cell_style",
        "story.table.cell_text",
        "story.table.glyph_report",
    } <= names
    assert all(
        row["unit"] == "ms" and math.isfinite(row["ms"]) and row["ms"] >= 0
        for row in spans
    )
