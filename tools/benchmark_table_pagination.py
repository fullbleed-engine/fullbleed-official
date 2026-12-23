"""Time one paginated invoice per render using an installed Fullbleed wheel."""

from __future__ import annotations

import argparse
import hashlib
import json
import platform
import statistics
import tempfile
import time
from importlib.metadata import version
from importlib.resources import files
from pathlib import Path

import fullbleed


CSS = """
@page { size: A4; margin: 16mm; }
body { margin: 0; font: 10pt Inter; color: #253046; }
table { width: 100%; border-collapse: collapse; }
th, td { padding: 5pt; text-align: right; border-bottom: .5pt solid #94a3b8; }
th { border-bottom: 2pt solid #235184; }
th:nth-child(2), td:nth-child(2) { text-align: left; }
.detail { color: #52627a; font-size: 9pt; }
"""


def invoice(count: int) -> str:
    rows = []
    for number in range(1, count + 1):
        qty = 1 + number % 7
        rows.append(
            f"<tr><td>{number}</td><td><strong>Print run {number:04d}</strong>"
            '<div class="detail">Artwork review and color proof</div></td>'
            f"<td>{qty}</td><td>18.00</td><td>{qty * 18}.00</td></tr>"
        )
    return (
        "<h1>Production invoice</h1><table><thead><tr><th>Line</th>"
        "<th>Service</th><th>Qty</th><th>Rate</th><th>Amount</th></tr></thead>"
        f"<tbody>{''.join(rows)}</tbody></table>"
    )


def measure(engine, count: int, repeats: int, path: Path) -> dict:
    html = invoice(count)
    samples = []
    reference = b""
    for index in range(repeats):
        start = time.perf_counter_ns()
        pdf = bytes(engine.render_pdf(html, CSS))
        samples.append((time.perf_counter_ns() - start) / 1e6)
        if index and pdf != reference:
            raise RuntimeError(f"PDF bytes changed between renders at {count} rows")
        reference = pdf
    path.write_bytes(reference)
    return {
        "rows": count,
        "pages": fullbleed.inspect_pdf(str(path))["page_count"],
        "input_sha256": hashlib.sha256((html + "\0" + CSS).encode()).hexdigest(),
        "pdf_sha256": hashlib.sha256(reference).hexdigest(),
        "median_ms": statistics.median(samples),
        "samples_ms": samples,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rows", type=int, nargs="+", default=[30, 150, 300])
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if min(args.rows) < 1 or args.repeats < 1:
        parser.error("row counts and repeats must be positive")

    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = fullbleed.PdfEngine(
        font_files=[str(font)], document_timestamp="2026-01-01T00:00:00Z"
    )
    engine.render_pdf(invoice(1), CSS)
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "invoice.pdf"
        results = [measure(engine, n, args.repeats, path) for n in args.rows]
    print(json.dumps({
        "fullbleed": version("fullbleed"),
        "python": platform.python_version(),
        "platform": platform.platform(),
        "font_sha256": hashlib.sha256(font.read_bytes()).hexdigest(),
        "results": results,
    }, indent=2))


if __name__ == "__main__":
    main()
