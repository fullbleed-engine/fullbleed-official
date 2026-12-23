# SPDX-License-Identifier: MIT
"""Run python print_run.py to create an itemized invoice with 300 print jobs."""

from html import escape
from importlib.resources import files
from pathlib import Path

from fullbleed import PdfEngine

CSS = """
@page {
  size: A4; margin: 18mm;
  @top-left { content: "LARKSPUR   /   PRESS"; color: #b43521;
              font: bold 9pt Inter; }
  @top-right { content: "INVOICE   /   LP-0264"; color: #243830;
               font: bold 9pt Inter; }
  @bottom-left { content: "March 2026    /    North Pier Editions";
                 color: #54645e; font: 9pt Inter; }
  @bottom-right { content: counter(page) "    /    " counter(pages);
                  color: #243830; font: bold 9pt Inter; }
}
body { margin: 0; color: #19352d; font: 10pt/1.35 Inter; }
header { border-top: 5pt solid #19352d; padding: 15pt 0 22pt; }
h1 { margin: 0 0 15pt; font-size: 32pt; letter-spacing: -1pt; }
.summary { display: flex; justify-content: space-between; }
.key { color: #9e321f; font-weight: bold; font-size: 8pt; margin-bottom: 3pt; }
.value { font-size: 12pt; font-weight: bold; }
table { width: 100%; border-collapse: collapse; }
th, td { padding: 6pt 7pt; text-align: right; border-bottom: .6pt solid #c4d1ca; }
th { background: #19352d; color: #fff; font-size: 9pt; }
th:first-child, td:first-child, th:nth-child(2), td:nth-child(2) { text-align: left; }
td:first-child { color: #9e321f; font-weight: bold; }
tbody tr:nth-child(even) { background: #f2f6f1; }
tr, .total { break-inside: avoid; }
.total { margin-top: 10pt; padding: 12pt; text-align: right;
         background: #e6eee4; border-left: 4pt solid #b43521; font-size: 14pt; }
"""


def usd(cents):
    return f"${cents // 100:,}.{cents % 100:02d}"


def invoice(jobs):
    rows = []
    total = 0
    for number, (description, quantity, price) in enumerate(jobs, 1):
        amount = quantity * price
        total += amount
        rows.append(
            f"<tr><td>P{number:04}</td><td>{escape(description)}</td>"
            f"<td>{quantity}</td><td>{usd(price)}</td><td>{usd(amount)}</td></tr>"
        )
    return f"""
    <header>
      <h1>Print production</h1>
      <div class="summary">
        <div><div class="key">BILL TO</div><div class="value">North Pier Editions</div></div>
        <div><div class="key">DUE DATE</div><div class="value">30 April 2026</div></div>
        <div><div class="key">AMOUNT DUE</div><div class="value">{usd(total)}</div></div>
      </div>
    </header>
    <table>
      <thead><tr><th>Job</th><th>Print &amp; finishing</th>
        <th>Qty</th><th>Unit price</th><th>Amount</th></tr></thead>
      <tbody>{''.join(rows)}</tbody>
    </table>
    <div class="total">{len(rows)} jobs &nbsp; / &nbsp; Total in USD &nbsp; <b>{usd(total)}</b></div>
    """


if __name__ == "__main__":
    # Each entry gives a description, quantity and unit price in US cents.
    products = [
        ("Folded map, 2 colors", 85),
        ("Letterpress cover, blind deboss", 240),
        ("Bookplate, gummed stock", 65),
        ("Exhibition poster, A2", 375),
        ("Postcard, trim & round corners", 45),
    ]
    jobs = []
    for i in range(300):
        description, cents = products[i % len(products)]
        jobs.append((description, 25 * (1 + i % 8), cents))

    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = PdfEngine(font_files=[str(font)], document_timestamp="2026-03-31T00:00:00Z")
    Path("print_run.pdf").write_bytes(engine.render_pdf(invoice(jobs), CSS))
