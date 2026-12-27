"""Print a sample tram ticket with an in-memory illustration and stylesheet."""

from argparse import ArgumentParser
from html import escape
from importlib.resources import files
from pathlib import Path

from fullbleed import AssetBundle, PdfEngine


RIDGE = b"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 504 110"
                 width="504" height="110">
  <path fill="#ffdda3" d="M0 0H504V110H0Z"/>
  <circle cx="305" cy="48" r="36" fill="#f55b32"/>
  <path fill="#e7935a" d="M0 70L82 13 113 44 142 28 209 75 245 52 294 78
    372 33 438 69 504 38V110H0Z"/>
  <path fill="#fff8e5" d="M43 40L82 13 113 44 89 32 79 38 72 29Z"/>
  <path fill="#277c78" d="M0 54L37 31 132 85 191 44 275 94 360 60 389 68
    472 21 504 43V110H0Z"/>
  <path fill="#103c40" d="M0 59L107 82 140 77 233 101 308 94 427 55 451 65
    504 37V110H0Z"/>
  <path stroke="#103c40" stroke-width="2" d="M0 62L294 0" fill="none"/>
  <g fill="#103c40">
    <path d="M133 31L159 25 160 30 150 32V41H145V33L134 36Z"/>
    <rect x="126" y="40" width="43" height="28" rx="6"/>
    <path d="M119 65L109 99H129ZM108 72L101 99H115ZM412 51L401 85H423ZM461 32L451 63H471ZM473 39L466 63H480Z"/>
  </g>
  <path fill="#ffefc6" d="M130 45H139V56H130ZM142 45H153V56H142ZM156 45H165V56H156Z"/>
  <path stroke="#ff7846" stroke-width="4" d="M128 61H167"/>
</svg>"""

CSS = b"""
@page { size: 504pt 264pt; margin: 0; }
body { margin: 0; color: #103c40; font: 10pt Inter; }
img { display: block; width: 504pt; height: 110pt; }
main { padding: 14pt 22pt 0; }
table { width: 100%; border-collapse: collapse; }
td { padding: 0; vertical-align: middle; }
.label { color: #277269; font-weight: bold; font-size: 8pt; letter-spacing: 1pt; }
.title { font-size: 24pt; font-weight: bold; letter-spacing: -0.6pt; }
.right { text-align: right; }
.badge { background: #ffdda3; padding: 5pt 9pt; font-size: 10pt; font-weight: bold; }
.details { margin-top: 11pt; border-top: 1pt solid #9fbdb6; }
.details .label td { padding-top: 10pt; }
.value td { padding-top: 3pt; font-weight: bold; font-size: 14pt; }
footer { padding: 12pt 22pt 0; color: #486965; font-size: 8pt; }
"""


def ticket_engine():
    bundle = AssetBundle()
    bundle.add_bytes("ridge.svg", RIDGE, "svg")
    bundle.add_bytes("ticket.css", CSS, "css")
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    bundle.add_bytes("Inter-Variable.ttf", font.read_bytes(), "font")
    engine = PdfEngine(document_title="Pine Ridge tram ticket")
    engine.register_bundle(bundle)
    return engine


def ticket(engine, rider):
    html = f"""
      <img src="ridge.svg" alt="A cable car above the mountains at sunrise">
      <main>
        <table><tr>
          <td><div class="label">PINE RIDGE TRAMWAY</div>
              <div class="title">Summit Express</div></td>
          <td class="right"><span class="badge">ONE WAY &nbsp; / &nbsp; PR-204</span></td>
        </tr></table>
        <table class="details">
          <tr class="label"><td>RIDER</td><td>DATE</td><td>BOARDING</td><td class="right">GATE</td></tr>
          <tr class="value"><td>{escape(rider)}</td><td>18 Jan 2027</td>
              <td>8:40 am</td><td class="right">B3</td></tr>
        </table>
      </main>
      <footer>Valley Station to North Peak &nbsp; / &nbsp; Sample ticket only</footer>
    """
    pdf = engine.render_pdf_bundled_assets(html)
    (preview,) = engine.render_image_pages_bundled_assets(html, dpi=144)
    return pdf, preview


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New directory for ticket.pdf and ticket.png")
    parser.add_argument("--rider", default="Alex Rivera")
    args = parser.parse_args()
    pdf, preview = ticket(ticket_engine(), args.rider)
    args.output.mkdir()
    (args.output / "ticket.pdf").write_bytes(pdf)
    (args.output / "ticket.png").write_bytes(preview)
    print(f"Wrote {args.output / 'ticket.pdf'} and {args.output / 'ticket.png'}")
