# SPDX-License-Identifier: MIT
"""Print a fictional shorebird census from two observation logs and one summary."""
from html import escape
from importlib.resources import files
from pathlib import Path

from fullbleed import AssetBundle, AssetKind, PdfEngine


SITES = ("North inlet", "Salt flats")
TIMES = ("06:00", "06:30", "07:00", "07:30", "08:00", "08:30")
# Each species has six counts at the inlet and six on the flats.
OBSERVATIONS = [
    ("Dunlin",          (23, 17, 31, 42, 38, 26), (35, 38, 43, 47, 56, 52)),
    ("Sanderling",      (17, 15, 19, 23, 21, 18), ( 8, 11, 13,  9, 12, 17)),
    ("Black turnstone", ( 5,  6,  5,  9,  8,  2), ( 2,  0,  0,  1,  3,  1)),
    ("Whimbrel",        ( 3,  4,  2,  3,  6,  7), ( 4,  7,  6,  5,  8, 11)),
    ("Semipalmated plover", (11, 14, 12, 15, 16,  9), (14,  8, 17, 12, 15, 12)),
    ("Long-billed curlew",  ( 1,  0,  2,  1,  3,  0), ( 2,  4,  4,  6,  5,  4)),
    ("Willet",          ( 8,  7,  8,  7, 11,  7), (10,  9, 10, 11, 13, 11)),
    ("Marbled godwit",  (14, 18, 22, 15, 17, 16), (25, 34, 23, 32, 35, 33)),
    ("Black oystercatcher", (4, 3, 4, 5, 3, 2),   ( 0,  0,  2,  0,  0,  0)),
    ("Least sandpiper", (21, 23, 29, 31, 32, 34), (44, 41, 50, 55, 48, 49)),
]


def coast(sun):
    return f"""
    <svg width="280" height="148" viewBox="0 0 280 148" xmlns="http://www.w3.org/2000/svg">
      <rect width="280" height="148" fill="#a5dace"/>
      <circle cx="{sun}" cy="65" r="43" fill="#ff8057"/>
      <path d="M0 85 Q53 76 145 84 T280 77 V148 H0Z" fill="#478d8b"/>
      <path d="M0 105 Q74 92 151 100 T280 95 V148 H0Z" fill="#23656b"/>
      <path d="M0 125 C89 116 149 141 280 104 V148 H0Z" fill="#fae0a4"/>
      <g stroke="#fff2ce" stroke-width="1.4" fill="none">
        <path d="M42 91H95M157 96H207M22 115H142M179 106H234M74 108H116"/>
      </g>
      <g fill="#103842">
        <path d="M17 24 Q47 20 62 30 Q76 13 113 17 Q83 23 64 41 Q40 28 17 24Z"/>
        <path d="M62 53 Q82 46 96 50 Q106 36 132 35 Q112 42 98 57 Q82 52 62 53Z"/>
        <path d="M176 86 Q193 89 204 82 Q215 72 225 68 Q238 65 241 73 L270 80
                 L240 77 Q235 80 227 79 Q221 85 218 91 Q207 106 191 95Z"/>
        <path d="M202 95 L199 121 L208 121 L197 123 L199 95 Z
                 M211 94 L219 118 L226 118 L217 120 L208 95 Z"/>
      </g>
      <circle cx="234" cy="72" r="1.6" fill="#fff2ce"/>
    </svg>"""


def chapter(site):
    name = escape(SITES[site])
    code = ("N", "S")[site]
    rows = []
    for slot, time in enumerate(TIMES):
        for species, north, south in OBSERVATIONS:
            series = (north, south)[site]
            value = series[slot]
            change = f"{value - series[slot - 1]:+d}" if slot else "—"
            rows.append(
                f"<tr><td>{code}-{len(rows) + 1:03}</td><td>{time}</td>"
                f"<td>{escape(species)}</td><td>{value}</td><td>{change}</td></tr>"
            )
    return f"""
    <section class="chapter" data-site="{name}">
      <div class="banner">
        <div class="title">
          <p class="label">FIELD LOG &nbsp; / &nbsp; 0{site + 1}</p>
          <h1>{name}</h1>
          <p>Six scans from 06:00 to 08:30</p>
        </div>
        {coast((193, 141)[site])}
      </div>
      <p class="intro">Shorebird survey &nbsp; / &nbsp; 17 April &nbsp; / &nbsp; Morning tide</p>
      <table>
        <thead><tr><th>Record</th><th>Time</th><th>Species</th><th>Count</th><th>Change</th></tr></thead>
        <tbody>{''.join(rows)}</tbody>
      </table>
    </section>"""


def summary():
    totals = [tuple(a + b for a, b in zip(north, south)) for _, north, south in OBSERVATIONS]
    windows = [sum(column) for column in zip(*totals)]
    peak = max(windows)
    rows = []
    for (species, north, south), series in zip(OBSERVATIONS, totals):
        cells = "".join(f"<td>{value}</td>" for value in series)
        rows.append(
            f"<tr><td>{escape(species)}</td>{cells}<td>{max(north)}</td>"
            f"<td>{max(south)}</td><td>{max(series)}</td></tr>"
        )
    labels = "".join(f"<th>{time}</th>" for time in TIMES)
    footer = "".join(f"<td>{n}</td>" for n in windows)
    return f"""
    <section class="summary">
      <p class="label">FIELD LOG &nbsp; / &nbsp; 03 &nbsp; &nbsp; &nbsp; BOTH SITES</p>
      <h1>Morning counts</h1>
      <p class="dek">The busiest scan was at {TIMES[windows.index(peak)]}, with {peak} birds across both sites.</p>
      <table>
        <thead><tr><th>Species</th>{labels}<th>Inlet high</th><th>Flats high</th><th>Peak</th></tr></thead>
        <tbody>{''.join(rows)}
          <tr class="total"><td>All species</td>{footer}<td>—</td><td>—</td><td>{peak}</td></tr>
        </tbody>
      </table>
      <p class="legend">Read the counts by scan<span>A bird seen again in a later scan counts in both scans.</span>
        and compare each species with its previous count<span>Compare the same species at the same site. A dash marks the first scan.</span>.
        The peak column uses simultaneous totals<span>The highest counts at the two sites can fall in different half hours.</span>.</p>
    </section>"""


CSS = """
@page {
  size: A4; margin: 52pt 42pt 45pt;
  @top-left { content: "TIDELANDS    /    SURVEY 07"; font: 8pt Atlas; color: #206666; }
  @top-right { content: string(site, first-except); font: 10pt Atlas; color: #133d45; }
  @bottom-left { content: "Coastal field studies    /    Sample data"; font: 8pt Atlas; color: #406365; }
  @bottom-right { content: counter(page) "   /   " counter(pages); font: 9pt Atlas; color: #133d45; }
}
@page recap {
  size: A4 landscape; margin: 48pt 42pt 46pt;
  @top-right { content: "Survey summary"; }
  @footnote { border-top: 0.7pt solid #28635f; padding-top: 6pt; }
}
* { box-sizing: border-box; margin: 0; padding: 0; }
html { font: 9pt/12pt Atlas; color: #153b41; }
.chapter + .chapter { break-before: page; }
.chapter { string-set: site attr(data-site); }
.banner { display: flex; justify-content: space-between; background: #123d45; color: white; }
.title { padding: 18pt; }
.label { color: #ffc67b; font-size: 8.5pt; letter-spacing: 1.6pt; }
h1 { font: 32pt/38pt Atlas; margin: 7pt 0 6pt; letter-spacing: -1pt; }
svg { display: block; width: 210pt; height: 111pt; }
.intro { margin: 14pt 0 10pt; font: 10pt/14pt Atlas; }
table { width: 100%; border-collapse: collapse; }
th, td { padding: 4pt 8pt; text-align: right; line-height: 12pt; }
th { background: #215d62; color: white; font-weight: 400; padding: 6pt 8pt; }
td { border-bottom: 0.5pt solid #cfdfda; }
tr:nth-child(even) td { background: #edf6f3; }
th:first-child, td:first-child, .chapter th:nth-child(2), .chapter td:nth-child(2),
.chapter th:nth-child(3), .chapter td:nth-child(3) { text-align: left; }
.chapter td:first-child { color: #397878; }
.summary { page: recap; break-before: page; }
.summary .label { color: #176366; }
.summary h1 { margin: 4pt 0; font-size: 28pt; }
.dek { font-size: 11pt; margin-bottom: 16pt; }
.summary td { padding: 6pt 8pt; }
.summary td:last-child { background: #fae0a4; }
.summary .total td { background: #123d45; color: white; }
.legend { margin-top: 13pt; }
.legend span { float: footnote; margin-right: 0.5em; }
.legend span { footnote-display: inline; footnote-policy: line; }
"""


def render():
    bundle = AssetBundle()
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    bundle.add_file(str(font), AssetKind.Font, name="Atlas")
    engine = PdfEngine(document_lang="en", document_timestamp="2026-01-01T00:00:00Z")
    engine.register_bundle(bundle)
    html = f"<main>{chapter(0)}{chapter(1)}{summary()}</main>"
    return engine.render_pdf_bundled_assets(html, CSS)


if __name__ == "__main__":
    Path("shorebirds.pdf").write_bytes(render())
