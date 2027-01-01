# SPDX-License-Identifier: MIT
"""Print a portrait brief and a paginated landscape appendix with one render."""

from pathlib import Path

from fullbleed import PdfEngine


MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()
AREAS = ["Estuary", "North Fork", "Ridge", "Pines", "East Bank", "Falls"]


def counts():
    """Six fictional trail counters per area. Replace with monthly observations."""
    season = (41, 45, 62, 78, 92, 108, 123, 115, 94, 77, 55, 42)
    for i in range(len(AREAS) * 6):
        yield [n * (8 + (i * 7) % 15) + (i * 37 + m * 47) % 91 for m, n in enumerate(season)]


# One vector illustration. The chart below is calculated separately from the table data.
VALLEY = """
<svg width="680" height="238" viewBox="0 0 680 238" role="img"
     aria-label="A river winds through the pine forests of a mountain valley">
  <rect width="680" height="238" fill="#f7dfa7"/>
  <circle cx="469" cy="83" r="57" fill="#f76738"/>
  <path fill="#d2a76c" d="M0 84L88 52L207 103L345 60L395 93L526 53L680 87V238H0Z"/>
  <path fill="#80ad9d" d="M0 43L45 36L132 81L195 72L322 137L416 92L451 102L573 67L680 53V238H0Z"/>
  <path fill="#347d72" d="M0 74L129 109L184 101L300 152L384 134L480 118L573 79L680 116V238H0Z"/>
  <path fill="#155954" d="M0 101Q129 106 262 155T680 102V238H0Z"/>
  <path fill="#fbeabc" d="M397 144Q299 163 399 169C594 179 274 193 302 238H151C199 193 552 187 379 174Q277 162 397 144Z"/>
  <path fill="#0c3834" d="M0 157Q75 158 170 193L0 252ZM680 138Q628 178 500 184L390 238H680Z"/>
  <g fill="#0c3834">
    <path d="M56 44L34 108H44L20 156H32L10 190H102L79 156H92L69 108H79Z"/>
    <path d="M131 104L113 150H120L100 186H163L143 150H150Z"/>
    <path d="M586 93L568 143H578L552 186H620L596 143H604Z"/>
    <path d="M641 51L619 110H628L607 151H618L597 190H680L660 151H672L651 110H663Z"/>
  </g>
  <path d="M272 34l9 4 9-4M307 51l7 3 7-3M258 55l6 3 6-3" fill="none" stroke="#0c3834" stroke-width="2"/>
</svg>
"""


def chart(totals):
    bars = []
    for i, value in enumerate(totals):
        height = round(96 * value / max(totals))
        color = "#ce4b25" if value == max(totals) else "#187767"
        bars.append(
            f'<rect x="{i * 32 + 4}" y="{100 - height}" width="24" height="{height}" fill="{color}"/>'
        )
    labels = "".join(f"<span>{m}</span>" for m in MONTHS)
    return f'<svg width="384" height="100">{"".join(bars)}</svg><div class="labels">{labels}</div>'


def report(rows):
    totals = [sum(values) for values in zip(*rows)]
    peak = totals.index(max(totals))
    low = totals.index(min(totals))
    header = "".join(f"<th>{m}</th>" for m in MONTHS)
    records = []
    for i, values in enumerate(rows):
        area, index = divmod(i, 6)
        group = f'<td rowspan="6" class="area">{AREAS[area]}</td>' if index == 0 else ""
        site = f"{chr(65 + area)}{index + 1:02}"
        cells = "".join(f"<td>{v:,}</td>" for v in values)
        records.append(f'<tr>{group}<td class="site">{site}</td>{cells}</tr>')

    return f"""<!doctype html>
    <html lang="en"><head><title>Finch Valley trail counts</title></head><body>
      <main>
        <section>
          <p class="eyebrow">TRAIL USE &nbsp; / &nbsp; ANNUAL REVIEW</p>
          <h1>A year on the trails</h1>
          <p class="deck">A count of crossings at {len(rows)} sites in Finch Valley.<span class="note">Fictional data.
            Each crossing counts once, so a return trip can register twice.</span></p>
          {VALLEY}
          <div class="stats">
            <div><strong>{sum(totals):,}</strong>Annual crossings</div>
            <div><strong>{max(totals):,}</strong>Peak month &nbsp; / &nbsp; {MONTHS[peak]}</div>
            <div><strong>{sum(totals[5:8]) / sum(totals):.0%}</strong>Share in June to August</div>
          </div>
          <div class="readout">
            <div><h2>Monthly crossings</h2>{chart(totals)}</div>
            <div><h2>Reading the counts</h2>
              <p>Each bar adds up all {len(rows)} sites for one month.
              The busiest month recorded {max(totals) / min(totals):.1f} times as many crossings
              as the quietest.</p>
              <p>{MONTHS[low]} was quietest, with {totals[low]:,} crossings across the network.</p></div>
          </div>
          <p class="jump"><a href="#monthly">Appendix &nbsp; / &nbsp; Monthly counts by site</a></p>
        </section>
        <section class="ledger" id="monthly">
          <table>
            <thead><tr><th class="area">Area</th><th class="site">Site</th>{header}</tr></thead>
            <tbody>{"".join(records)}</tbody>
          </table>
        </section>
      </main>
    </body></html>"""


CSS = """
@page {
    size: A4; margin: 54pt 42pt 48pt;
    @top-left { content: "FINCH VALLEY    /    FIELD NOTES"; color: #10564e; font: bold 9pt Helvetica }
    @top-right { content: "TRAIL NETWORK     2025"; color: #10564e; font: 9pt Helvetica }
    @bottom-left { content: "Annual trail counts    /    Sample report"; color: #46645d; font: 9pt Helvetica }
    @bottom-right { content: counter(page) "   /   " counter(pages); color: #10564e; font: bold 9pt Helvetica }
    @footnote { border-top: 1pt solid #b1c7be; padding-top: 9pt }
}
@page ledger {
    size: A4 landscape;
    @top-right { content: "MONTHLY CROSSINGS BY SITE     /     2025"; color: #10564e; font: bold 9pt Helvetica }
}
* { box-sizing: border-box; margin: 0; padding: 0 }
body { color: #103c36; font: 11pt/16pt Helvetica }
.eyebrow { color: #b54420; font: bold 10pt/14pt Helvetica; letter-spacing: 1pt;
            border-top: 2pt solid #103c36; padding-top: 17pt }
h1 { font: bold 48pt/56pt Helvetica; letter-spacing: -1.6pt; margin: 8pt 0 3pt }
.deck { font: 15pt/22pt Helvetica; margin-bottom: 24pt }
.note { float: footnote; font: 9pt/12pt Helvetica; color: #46645d }
.stats, .readout, .labels { display: grid }
.stats { grid-template-columns: 36% 34% 30%; padding: 20pt 0 23pt; border-bottom: 1pt solid #aac2b9 }
.stats div { font: 10pt/15pt Helvetica }
strong { display: block; font: bold 26pt/34pt Helvetica; color: #10564e }
.readout { grid-template-columns: 288pt 1fr; gap: 32pt; padding-top: 24pt }
h2 { font: bold 14pt/19pt Helvetica; margin-bottom: 12pt }
.readout p { font: 11pt/16pt Helvetica; margin-bottom: 9pt }
.labels { grid-template-columns: repeat(12, 1fr); text-align: center; font: 8pt/17pt Helvetica }
.jump { margin-top: 23pt; padding: 13pt 14pt; background: #e7f1eb }
.jump a { color: #10564e; text-decoration: none; font-weight: bold }
.jump a::after { content: leader(".") "  " target-counter(attr(href), page) }
.ledger { page: ledger }
table { border-collapse: collapse; width: 100%; table-layout: fixed }
th, td { text-align: right; padding: 6pt; font: 10pt/13pt Helvetica }
th { color: white; background: #103c36; font-weight: bold; padding: 8pt 6pt }
td { border-bottom: 0.5pt solid #c8d9d3 }
tbody tr:nth-child(even) td { background: #eff5f0 }
.area { text-align: left; width: 76pt }
td.area { background: #d7e8dd; vertical-align: top; font-weight: bold; border-color: white }
.site { text-align: center; width: 42pt; font-weight: bold }
"""


if __name__ == "__main__":
    engine = PdfEngine(document_lang="en", document_timestamp="2026-01-01T00:00:00Z")
    Path("finch-valley.pdf").write_bytes(engine.render_pdf(report(list(counts())), CSS))
