# Print several PDFs from one Python engine

Set up the fonts, stylesheets and document metadata once. Pass the configured
`PdfEngine` to several threads when each job supplies its own HTML and CSS.
Concurrent reads are available in the 2.5.64 maintenance build and in the
development build containing this change. With 2.5.63 or earlier, use a
separate engine per worker or submit calls one at a time.

## Four independent orders

Run the example in an empty directory with the matching wheel installed.
Each order produces a separate PDF. The main thread writes each file after
the workers return their bytes.

```python
from concurrent.futures import ThreadPoolExecutor
from html import escape
from importlib.resources import files
from pathlib import Path

from fullbleed import PdfEngine

font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
engine = PdfEngine(font_files=[str(font)], document_title="Dispatch notes")
css = """
    @page { size: A5; margin: 18mm }
    body { font: 12pt Inter; color: #163933 }
    h1 { font-size: 28pt; border-top: 4pt solid #137763; padding-top: 8pt }
"""
orders = [(41, "Cedar"), (42, "Juniper"), (43, "Maple & Pine"), (44, "Alder")]


def render(order):
    number, customer = order
    html = f"<h1>Order {number}</h1><p>Ship to {escape(customer)}</p>"
    return number, engine.render_pdf(html, css)


with ThreadPoolExecutor(max_workers=4) as pool:
    for number, pdf in pool.map(render, orders):
        with Path(f"order-{number}.pdf").open("xb") as output:
            output.write(pdf)
```

## What can overlap

- Render PDFs, compile templates, generate previews and read engine metadata.
  Each call shares the same configured engine. Give file-writing methods
  distinct destinations, including preview directories and hash files.
- Register assets and stylesheets before submitting jobs. Set metadata such
  as `document_title` when the engine is idle. An overlapping change raises
  `RuntimeError` immediately. To print orders with different PDF titles or
  font sets, use separate engines.
- Choose a worker count that fits the available memory. Each in-flight
  document needs its own layout and output buffers. Four is an example,
  and timings depend on the documents and machine.

The [regression tests](../tests/test_fullbleed_concurrent_rendering.py)
compare four 120-row reports with serial output, read the rows back from
the PDFs and check that an active batch prevents reconfiguration.
