"""Print a packing list with a local COLR font and the Fullbleed source build."""
from argparse import ArgumentParser
from pathlib import Path

from fullbleed import PdfEngine

HTML = """
<header>
  <table class="brand"><tr><td>KESTREL &nbsp; / &nbsp; FIELD SUPPLY</td>
    <td class="right">WH &nbsp; 04</td></tr></table>
  <table class="title"><tr><td><h1>Packing list</h1>
    <div class="order">ORDER &nbsp; KS-4091 &nbsp; &nbsp; / &nbsp; &nbsp; PARCEL &nbsp; 1 OF 1</div></td>
    <td class="icon box">📦</td></tr></table>
</header>
<main>
  <table class="route"><tr>
    <td><div class="label">DESTINATION</div>North Ridge Outpost</td>
    <td class="right"><div class="label">DEPARTURE</div>18 Mar 2027</td>
  </tr></table>
  <table class="items">
    <thead><tr><th>BIN</th><th>CONTENTS</th><th class="right">QTY</th></tr></thead>
    <tbody>
      <tr><td>A-04</td><td>Field journal<br><small>Grid / moss</small></td><td class="qty">2</td></tr>
      <tr><td>B-12</td><td>Map case<br><small>Canvas / ochre</small></td><td class="qty">1</td></tr>
      <tr><td>C-07</td><td>Trail pencil<br><small>Cedar / HB</small></td><td class="qty">3</td></tr>
    </tbody>
  </table>
  <table class="summary"><tr><td class="icon">✅</td>
    <td>Checked by Lane</td><td class="right">6 pieces</td></tr></table>
  <table class="sign"><tr><td>RECEIVED BY</td><td>DATE</td></tr></table>
  <table class="note"><tr><td class="icon">🧾</td>
    <td><strong>Keep this slip for exchanges.</strong><br>Quote KS-4091 and the item name.</td>
  </tr></table>
</main>
"""

CSS = """
@page { size: A5; margin: 0; }
body { margin: 0; color: #173b32; font-family: Helvetica; font-size: 11pt; }
table { width: 100%; border-collapse: collapse; }
td, th { padding: 0; text-align: left; vertical-align: middle; }
header { background: #163d33; color: #fff9e8; padding: 25pt 28pt 22pt;
         border-top: 7pt solid #f69c57; }
.brand, .label, th, .order { font: bold 8pt Helvetica; letter-spacing: 1pt; }
.brand { color: #f8b878; }
.right, .qty { text-align: right; }
.title { margin-top: 13pt; }
h1 { font: 43pt "Times-Roman"; margin: 0 0 4pt; }
.icon { font: 20pt "Noto Color Emoji"; width: 39pt; }
.box { width: 76pt; font-size: 52pt; text-align: right; }
main { padding: 22pt 28pt 0; }
.route { font-size: 13pt; margin-bottom: 22pt; }
.label { margin-bottom: 5pt; color: #476859; }
th { border-bottom: 1.5pt solid #173b32; padding-bottom: 7pt; }
.items td { border-bottom: 0.6pt solid #b6c8bd; padding: 12pt 0; }
.items td:first-child { width: 61pt; font: 10pt Courier; }
.items td:nth-child(2) { font-size: 13pt; }
small { font-size: 9pt; color: #476859; margin-top: 2pt; }
.qty { font-size: 17pt; }
.summary { margin-top: 9pt; font-weight: bold; }
.sign { margin-top: 15pt; }
.sign td { width: 70%; font: bold 7pt Helvetica; color: #476859;
           padding: 0 0 21pt; border-bottom: 0.6pt solid #7d988a; }
.sign td:last-child { width: 30%; }
.note { margin-top: 17pt; background: #f7f1df; line-height: 1.35; font-size: 10pt; }
.note td { padding: 11pt 0; }
.note .icon { padding-left: 13pt; }
"""


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("font", type=Path, help="Path to Noto-COLRv1.ttf")
    parser.add_argument("output", type=Path, nargs="?", default=Path("packing-list.pdf"))
    args = parser.parse_args()
    engine = PdfEngine(font_files=[str(args.font.resolve(strict=True))])
    data = engine.render_pdf(HTML, CSS)
    with args.output.open("xb") as out:
        out.write(data)
    print(f"Wrote {args.output} ({len(data):,} bytes)")


if __name__ == "__main__":
    main()
