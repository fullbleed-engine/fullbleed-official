# SPDX-License-Identifier: MIT
"""Create the Hindi and English reading festival programme in the current directory."""
from html import escape
from importlib.resources import files
from pathlib import Path

from fullbleed import AssetBundle, AssetKind, PdfEngine


SESSIONS = [
    ("10:00", "विद्यार्थी कवि सम्मेलन", "Student poetry reading", "01"),
    ("12:30", "मुंबई की कहानियाँ", "Stories from Mumbai", "02"),
    ("15:00", "कवि से बातचीत", "Meet the poet", "03"),
]


# The arch, rising sun and open book are drawn in the PDF, with no image files.
BOOK = """
<svg width="188" height="224" viewBox="0 0 188 224" xmlns="http://www.w3.org/2000/svg">
  <path fill="#ffb542" d="M4 215V96a90 90 0 0 1 180 0v119Z"/>
  <circle cx="94" cy="96" r="49" fill="#ed5134"/>
  <path fill="#342556" d="M4 170L34 139L94 165L154 139L184 170V215H4Z"/>
  <path fill="#ff8460" d="M14 151L94 174L174 151V203H14Z"/>
  <path fill="#fff3cf" d="M18 116Q54 113 92 144V199Q64 174 18 176Z"/>
  <path fill="#fff3cf" d="M170 116Q134 113 96 144V199Q124 174 170 176Z"/>
  <path fill="#fff3cf" d="M32 98Q68 96 92 140Q63 115 32 112ZM156 98Q120 96 96 140Q125 115 156 112Z"/>
  <path fill="none" stroke="#342556" stroke-width="2"
        d="M26 131Q54 131 81 151M26 142Q54 142 81 162M26 153Q54 153 67 164
           M162 131Q134 131 107 151M162 142Q134 142 107 162M162 153Q134 153 121 164"/>
  <path fill="#fff3cf" d="M94 20L98 33L109 37L98 41L94 54L90 41L79 37L90 33Z"/>
  <path fill="#342556" d="M60 68Q72 66 79 74Q85 63 98 65Q84 69 79 81Q72 72 60 68Z
                           M99 86Q113 84 119 94Q128 82 139 83Q126 89 119 100Q111 91 99 86Z"/>
</svg>"""


def programme(sessions):
    rows = "".join(
        f'<tr><td class="time">{escape(time)}</td>'
        f'<td class="name">{escape(hindi)}<div lang="en">{escape(english)}</div></td>'
        f'<td class="room">{escape(room)}</td></tr>'
        for time, hindi, english, room in sessions
    )
    return f"""<!doctype html>
<html lang="hi"><head><meta charset="utf-8"><title>अक्षर | Akshar</title></head>
<body>
  <div class="hero">
    <div class="row top" lang="en"><span>AKSHAR / JAIPUR</span><span>07 FEB 2027</span></div>
    <div class="row poster">
      <div class="title">
        <div class="festival">किताबें<br>और कविता</div>
        <div class="subtitle" lang="en">Books &amp; Poetry</div>
      </div>
      <div class="book">{BOOK}</div>
    </div>
  </div>
  <div class="agenda">
    <div class="row heading"><span>कार्यक्रम</span><span lang="en">PROGRAMME</span></div>
    <table><thead><tr lang="en"><th>TIME</th><th>SESSION</th><th class="room">HALL</th></tr></thead>
      <tbody>{rows}</tbody>
    </table>
    <div class="row foot"><div class="admission">निःशुल्क प्रवेश</div><span lang="en">FREE ENTRY</span></div>
  </div>
</body></html>"""


CSS = """
@page { size: 420pt 595pt; margin: 0 }
* { margin: 0; padding: 0 }
body { background: #fff7e6; color: #342556; font: 12pt/17pt Akshar }
.row { display: flex; justify-content: space-between; align-items: center }
.hero { background: #342556; padding: 22pt 26pt 12pt; color: #fff3cf }
.top, .heading span[lang], .foot span[lang], th {
    font: bold 9pt/13pt Akshar
}
.top { color: #ffbf50; border-bottom: 0.7pt solid #937a94; padding-bottom: 11pt }
.poster { padding-top: 13pt }
.title { width: 217pt }
.festival { font: 41pt/50pt Akshar }
.subtitle { font: 17pt/24pt Akshar; color: #ffbf50; margin-top: 9pt }
.book { width: 141pt; height: 168pt }
.agenda { padding: 18pt 26pt 0 }
.heading { font: 26pt/34pt Akshar; padding-bottom: 12pt }
table { width: 100%; border-collapse: collapse; text-align: left }
th { text-align: left; padding: 7pt 0; border-top: 1.6pt solid #342556 }
td { vertical-align: middle; padding: 10pt 0; border-top: 0.7pt solid #cbbda9 }
.time { width: 87pt; font: 17pt/25pt Akshar; color: #b33822 }
.name { font: 17pt/24pt Akshar }
.name div { font: 10pt/15pt Akshar; color: #655775 }
.room { width: 48pt; text-align: right }
td.room { font: 17pt/25pt Akshar }
.admission { white-space: pre }
.foot { margin-top: 6pt; border-top: 1.6pt solid #342556; padding-top: 13pt;
        font: 14pt/21pt Akshar; color: #b33822 }
"""


def render(directory):
    font = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle = AssetBundle()
    bundle.add_file(str(font), AssetKind.Font, name="Akshar")
    engine = PdfEngine(document_lang="hi-IN", document_timestamp="2027-01-01T00:00:00Z")
    engine.register_bundle(bundle)
    path = directory / "programme.pdf"
    path.write_bytes(engine.render_pdf(programme(SESSIONS), CSS))
    [page] = engine.render_finalized_pdf_image_pages(str(path), 144)
    (directory / "programme.png").write_bytes(page)


if __name__ == "__main__":
    render(Path.cwd())
