# SPDX-License-Identifier: MIT
"""Print two independent screen-print job sheets in a new directory."""

from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from html import escape
from importlib.resources import files
from pathlib import Path
import sys

# The downloadable project puts the standalone module beside this script.
# In a checkout, build and install the wheel containing fullbleed.isolated.
if Path(__file__).with_name("fullbleed_worker.py").is_file():
    from fullbleed_worker import Renderer
else:
    from fullbleed.isolated import Renderer


@dataclass(frozen=True)
class Edition:
    number: int
    title: str
    artist: str
    copies: int
    accent: str
    dark: str
    spot: str
    key: str
    sun: int


JOBS = (
    Edition(341, "Last Light", "Marin Fox", 120, "#f05533", "#142e45", "Vermilion", "Midnight", 824),
    Edition(342, "High Summer", "Leni Park", 75, "#f5ad31", "#3c2859", "Saffron", "Aubergine", 335),
)


def proof(job):
    """Draw the two inks and the unprinted paper as a wide landscape."""
    water = "".join(
        f'<path d="M{job.sun - w} {y}h{w * 2}" stroke="{job.accent}" stroke-width="{h}"/>'
        for y, w, h in [(324, 156, 16), (349, 119, 12), (371, 136, 9), (392, 87, 7),
                        (411, 98, 7), (432, 70, 6), (451, 43, 4), (468, 25, 3)]
    )
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="510"
                   viewBox="0 0 1200 510">
      <rect width="1200" height="510" fill="#f4ecda"/>
      <circle cx="{job.sun}" cy="215" r="170" fill="{job.accent}"/>
      <path fill="{job.dark}" d="M0 115L94 148L140 145L272 204L386 222L488 281L642 300H0Z
        M1200 200L1110 226L1073 224L940 284L752 300H1200Z"/>
      <path fill="#f4ecda" d="M0 207L120 229L173 252L365 285L402 300H0Z"/>
      <path fill="{job.dark}" d="M0 229L136 255L213 278L287 285L384 313H0Z"/>
      <rect y="300" width="1200" height="210" fill="#f4ecda"/>
      {water}
      <path stroke="{job.dark}" stroke-width="5" d="M0 301H1200M0 328H404M1062 329H1200
        M411 341H543M39 360H241M998 366H1161M166 387H376M8 411H157M899 418H1117"/>
      <path fill="{job.dark}" d="M0 355L87 394L155 399L252 437L314 440L496 485L690 510H0Z
        M1200 367L1102 400L1071 426L963 442L889 482L728 510H1200Z"/>
      <path fill="{job.dark}" d="M470 119Q520 105 555 126Q587 87 646 83Q591 104 560 151Q532 123 470 119Z
        M610 172Q634 163 657 176Q684 151 714 154Q683 162 659 192Q642 176 610 172Z"/>
    </svg>""".encode()


CSS = """
@page { size: 450pt 636pt; margin: 26pt 27pt; }
* { margin: 0; padding: 0; }
body { font-family: Inter; font-size: 10pt; color: #172127; }
table { width: 100%; border-collapse: collapse; }
td { vertical-align: middle; }
.right { text-align: right; }
.brand { font-size: 15pt; line-height: 21pt; font-weight: 700; letter-spacing: -0.5pt; }
.label { font-size: 8pt; font-weight: 700; line-height: 12pt; letter-spacing: 1pt; }
.banner { border-top: 2pt solid #172127; margin-top: 8pt; padding-top: 14pt; }
h1 { font-size: 39pt; letter-spacing: -1.4pt; line-height: 46pt; font-weight: 700; }
.credit { font-size: 10pt; line-height: 15pt; color: #455058; margin-bottom: 15pt; }
img { display: block; width: 396pt; height: 168.3pt; }
.inks { padding-top: 8pt; font-size: 9pt; line-height: 15pt; }
.swatch { display: inline-block; width: 10pt; height: 10pt; margin-right: 4pt; }
.run { margin-top: 20pt; border-top: 1.5pt solid #172127; }
.run td { border-bottom: 0.6pt solid #bfc5c5; padding: 8pt 0; line-height: 15pt; }
.run td:first-child { width: 32%; }
.run td.right { width: 20%; }
.note { margin-top: 16pt; line-height: 15pt; }
.sign { margin-top: 40pt; }
.sign td { border-top: 1pt solid #172127; padding-top: 6pt; }
"""


def document(job):
    spare = 10
    html = f"""
    <table><tr><td class="brand">Tidepool Press</td>
      <td class="label right">PRINT JOB &nbsp; / &nbsp; {job.number}</td></tr></table>
    <div class="banner">
      <h1>{escape(job.title)}</h1>
      <p class="credit">Art by {escape(job.artist)} &nbsp; / &nbsp; Two-colour screen print</p>
    </div>
    <img src="proof.svg" alt="Two birds over a bay in the evening sun">
    <table class="inks"><tr>
      <td><span class="swatch" style="background:{job.accent}"></span>01 &nbsp; {escape(job.spot)}</td>
      <td><span class="swatch" style="background:{job.dark}"></span>02 &nbsp; {escape(job.key)}</td>
      <td class="right">Paper &nbsp; / &nbsp; Ivory</td>
    </tr></table>
    <table class="run">
      <tr><td class="label">PAPER</td><td>Ivory cotton</td><td class="right">300 gsm</td></tr>
      <tr><td class="label">TRIM SIZE</td><td>Landscape</td><td class="right">400 x 170 mm</td></tr>
      <tr><td class="label">EDITION</td><td>Signed and numbered</td><td class="right">{job.copies} prints</td></tr>
      <tr><td class="label">PULL LIST</td><td>Includes {spare} setup sheets</td>
        <td class="right"><b>{job.copies + spare} sheets</b></td></tr>
    </table>
    <p class="note"><b>Print the sun first.</b> Let it dry before pulling the second colour.
      Leave the light areas unprinted so the paper shows through.</p>
    <table class="sign"><tr><td class="label">APPROVED BY</td>
      <td class="label right">DATE</td></tr></table>"""
    return html, CSS


def main(directory):
    output = Path(directory)
    output.mkdir()
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf").read_bytes()
    renderer = Renderer(max_workers=2)

    def render(job):
        html, css = document(job)
        # Each job supplies its own bytes under the same two names.
        assets = {"Inter-Variable.ttf": font, "proof.svg": proof(job)}
        return renderer.render_pdf(html, css, assets=assets, timeout=15)

    with ThreadPoolExecutor(max_workers=2) as workers:
        results = list(workers.map(render, JOBS))
    for job, pdf in zip(JOBS, results):
        path = output / f"press-{job.number}.pdf"
        path.write_bytes(pdf)
        print(f"{path} ({len(pdf)} bytes)")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Run python press.py OUTPUT_DIRECTORY")
    main(sys.argv[1])
