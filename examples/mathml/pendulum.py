# SPDX-License-Identifier: MIT
"""Print one physics field note using MathML, a vector diagram and two bundled fonts."""

from importlib.resources import files
from math import pi, sqrt
from pathlib import Path

from fullbleed import AssetBundle, AssetKind, PdfEngine

# The longer pendulum is four times as long. Change this first length
# in centimetres to print a new pair of predictions.
SHORT_CM = 25
GRAVITY = 9.81  # metres per second squared

PENDULUM = """
<svg width="272" height="239" viewBox="0 0 272 239" xmlns="http://www.w3.org/2000/svg">
  <path d="M11 160A185 185 0 0 0 261 160" stroke="#c6c1ff"
        stroke-dasharray="4 5" stroke-width="2" fill="none"/>
  <path d="M136 24V209M136 24L11 160M136 24L261 160" stroke="#827ec3"
        stroke-width="1.6" fill="none"/>
  <path d="M136 24L211 193" stroke="#ffdf74" stroke-width="3"/>
  <path d="M85 16H187" stroke="#cbc7ff" stroke-width="4"/>
  <circle cx="136" cy="24" r="7" fill="#ffdf74"/>
  <circle cx="136" cy="209" r="25" stroke="#8782c6" fill="#262451" stroke-width="1.8"/>
  <circle cx="61" cy="193" r="25" stroke="#bdafff" fill="#514499" stroke-width="2"/>
  <circle cx="211" cy="193" r="26" fill="#ff714d"/>
  <circle cx="202" cy="184" r="7" fill="#ffdf74"/>
  <path d="M109 99A80 80 0 0 0 167 98M155 95L167 98L161 109"
        fill="none" stroke="#ffdf74" stroke-width="2.5"/>
</svg>"""

PERIOD = """
<math display="block" alttext="T = 2 pi sqrt(L/g)">
  <mi>T</mi><mo>=</mo><mn>2</mn><mi>π</mi>
  <msqrt><mfrac><mi>L</mi><mi>g</mi></mfrac></msqrt>
</math>"""

RATIO = """
<math display="block">
  <mfrac><msub><mi>T</mi><mn>2</mn></msub><msub><mi>T</mi><mn>1</mn></msub></mfrac>
  <mo>=</mo>
  <msqrt><mfrac><msub><mi>L</mi><mn>2</mn></msub><msub><mi>L</mi><mn>1</mn></msub></mfrac></msqrt>
  <mo>=</mo><msqrt><mn>4</mn></msqrt><mo>=</mo><mn>2</mn>
</math>"""


def prediction(index, length_cm):
    seconds = 2 * pi * sqrt(length_cm / 100 / GRAVITY)
    return f"""
    <tr>
      <td>0{index}</td>
      <td>{length_cm} cm</td>
      <td>{seconds:.2f} s</td>
      <td>{10 * seconds:.2f} s</td>
    </tr>"""


def worksheet(length_cm):
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>The pendulum</title></head>
<body>
  <div class="head">
    <div class="row bar"><span>FIELD NOTES &nbsp; / &nbsp; PHYSICS</span><span>01 &nbsp; MOTION</span></div>
    <div class="row poster">
      <div class="intro">
        <h1>Time a<br>pendulum</h1>
        <p>A string four times as long. Will each swing take four times as long?</p>
      </div>
      <div class="art">{PENDULUM}</div>
    </div>
  </div>
  <div class="notes">
    <div class="row models">
      <div class="model">
        <h2>01 &nbsp; One full swing</h2>
        <div class="equation period">{PERIOD}</div>
        <p>The period T is the time to swing out and back. Measure length L in metres from the pivot to the centre of the weight.</p>
      </div>
      <div class="model">
        <h2>02 &nbsp; Compare lengths</h2>
        <div class="equation">{RATIO}</div>
        <p>Gravity is the same in both trials, so it cancels in the ratio. Four times the length gives twice the period.</p>
      </div>
    </div>
    <div class="row subhead"><h2>Predicted times</h2><span>SMALL ANGLES</span></div>
    <table>
      <thead><tr><th>Trial</th><th>Length</th><th>1 swing</th><th>10 swings</th></tr></thead>
      <tbody>{prediction(1, length_cm)}{prediction(2, 4 * length_cm)}</tbody>
    </table>
    <p class="caption">Calculated before rounding, with
      <math><mi>g</mi><mo>=</mo><mn>{GRAVITY}</mn><mspace width="0.25em"/><mtext>m</mtext>
      <mo>/</mo><msup><mtext>s</mtext><mn>2</mn></msup></math>.</p>
    <div class="prompt"><b>Try it.</b> Release the weight from a small angle without pushing.
      Time ten complete swings and divide by ten. How close is your result?</div>
  </div>
</body></html>"""


CSS = """
@page { size: 540pt 756pt; margin: 0 }
* { margin: 0; padding: 0 }
body { background: #fffbf2; color: #262451; font: 11pt/16pt Study, 'Noto Sans Math' }
.row { display: flex; justify-content: space-between; align-items: center }
.head { background: #262451; color: #fffbf2; padding: 22pt 32pt 14pt }
.bar, .subhead span, th { font: bold 9pt/13pt Study; letter-spacing: 1pt }
.bar { border-bottom: 0.8pt solid #827ec3; color: #ffdf74; padding-bottom: 12pt }
.poster { padding-top: 10pt }
.intro { width: 250pt }
h1 { font: bold 42pt/46pt Study; letter-spacing: -1pt }
.intro p { font: 14pt/19pt Study; margin-top: 12pt; color: #dedbff; width: 245pt }
.art { width: 204pt; height: 180pt }
.notes { padding: 24pt 32pt 0 }
.models { align-items: flex-start }
.model { width: 223pt }
h2 { font: bold 15pt/20pt Study }
.equation { color: #4532a5; font: 19pt/24pt Study, 'Noto Sans Math'; padding: 16pt 0 }
.period { padding: 20.5pt 0 }
.subhead { margin-top: 24pt; border-top: 1.5pt solid #262451; padding: 12pt 0 9pt }
.subhead span { color: #5746a4 }
table { width: 100%; border-collapse: collapse }
th, td { text-align: right; padding: 8pt }
th { background: #e6e0ff; color: #3c327e }
td { border-bottom: 0.6pt solid #b9b1d1; font: 14pt/19pt Study }
th:first-child, td:first-child { text-align: left }
.caption { font-size: 10pt; margin-top: 8pt }
.prompt { border-left: 4pt solid #ff714d; background: #ffebc6; padding: 14pt; margin-top: 17pt }
"""


def render(directory):
    bundle = AssetBundle()
    fonts = files("fullbleed_assets").joinpath("fonts")
    for name, filename in (
        ("Study", "NotoSans-Regular.ttf"),
        ("Noto Sans Math", "NotoSansMath-Regular.ttf"),
    ):
        bundle.add_file(str(fonts.joinpath(filename)), AssetKind.Font, name=name)
    engine = PdfEngine(document_lang="en", document_timestamp="2026-01-01T00:00:00Z")
    engine.register_bundle(bundle)
    output = directory / "pendulum.pdf"
    output.write_bytes(engine.render_pdf(worksheet(SHORT_CM), CSS))
    [page] = engine.render_finalized_pdf_image_pages(str(output), 144)
    (directory / "pendulum.png").write_bytes(page)


if __name__ == "__main__":
    render(Path.cwd())
