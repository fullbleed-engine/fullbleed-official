# Print one ticket

A pickup ticket travels with the order. Give the job number the largest
type so the person at the counter can read it from the shelf.

## Prepare Python

Use a fresh virtual environment with Python 3.10 or later. Install the engine
from the Fullbleed wheel index.

```sh
python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.60
```

## Make a four-inch sheet

Save the following as `ticket.py`. Run `python ticket.py` in an empty folder.
The script writes `pickup.pdf` and replaces any earlier file of that name.

```python
from pathlib import Path
from importlib.resources import files
from fullbleed import PdfEngine

font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
press = PdfEngine(font_files=[str(font)])
ticket = """
<h1>P041</h1>
<p>Harbor print / 24 copies</p>
<p>Thursday pickup</p>
"""
style = """
@page { size: 4in 6in; margin: 0.35in; }
body { font: 14pt Inter; color: #202e54; }
h1 { font-size: 48pt; border-bottom: 3pt solid #e76839; }
"""
Path("pickup.pdf").write_bytes(press.render_pdf(ticket, style))
```

Change the pickup day and run it again. Confirm the job number and quantity
stay the same. Then [check the run](checks.md).
