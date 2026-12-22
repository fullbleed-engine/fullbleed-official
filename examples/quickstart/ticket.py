# SPDX-License-Identifier: MIT
"""Run python ticket.py to make a 4 × 6 inch pickup ticket, with no external assets."""

from html import escape
from pathlib import Path

from fullbleed import PdfEngine


def ticket(number, customer, window, items):
    lines = "".join(
        f'<div class="row item"><span>{escape(product)}</span><b>{count}</b></div>'
        for product, count in items
    )
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Pickup ticket</title></head>
<body>
  <div class="row">
    <span class="brand">Stem &amp; Field</span>
    <div class="status"><div class="badge">READY</div></div>
  </div>
  <div class="pickup">
    <div class="caption">PICKUP NUMBER</div>
    <div class="number">#{escape(number)}</div>
  </div>
  <div class="details">
    <div class="name">{escape(customer)}</div>
    <div class="window">{escape(window)}</div>
  </div>
  <div class="row caption rule"><span>ORDER</span><span>QTY</span></div>
  {lines}
  <div class="note">Keep upright and out of direct sunlight.</div>
</body></html>"""


css = """
@page { size: 4in 6in; margin: 0.25in; }
body { margin: 0; color: #133d37; font: 16px/1.3 Helvetica, sans-serif; }
.row { display: flex; justify-content: space-between; align-items: center; }
.brand { font: bold 25px/32px Georgia, serif; }
.status { flex: none; }
.badge { width: 100%; font: bold 12px/24px Helvetica; background: #c9f25f;
         padding: 0 10px; box-sizing: border-box; border-radius: 12px; }
.pickup { margin-top: 20px; background: #133d37; color: #fff; padding: 18px; }
.caption { font: bold 11px/16px Helvetica; letter-spacing: 1.6px; }
.number { font: bold 68px/76px Helvetica; letter-spacing: -2px; }
.details { height: fit-content; margin: 19px 0 24px; }
.name { font: bold 24px/32px Helvetica; }
.window { color: #41645c; }
.rule { padding-bottom: 8px; border-bottom: 2px solid #133d37; }
.item { padding: 10px 0; border-bottom: 1px solid #a6beb4; }
.note { margin-top: 19px; font: italic 15px/22px Georgia, serif; }
"""


if __name__ == "__main__":
    html = ticket("047", "Robin Chen", "Saturday, 9 to 11 am", [
        ("Market bouquet", 1), ("Eucalyptus bunch", 2), ("Ceramic vase", 1),
    ])
    Path("pickup.pdf").write_bytes(PdfEngine().render_pdf(html, css))
