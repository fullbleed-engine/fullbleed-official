<!-- SPDX-License-Identifier: MIT -->
# Printable projects

[Edit the illustrated workshop ticket](https://docs.fullbleed.dev/playground/#ticket) and [export your project](https://docs.fullbleed.dev/guides/playground-walkthrough/#edit-a-workshop-ticket).
[Make a smaller ticket in Python, Node.js or Rust](../../README.md#your-first-pdf)
or choose a project with more data and a stylesheet. The commands below use
the published packages. Run each demo in a fresh directory.

[Python](#python) · [Node.js](#nodejs) · [Go](../../README.md#go) · [Rust](#rust) · [Java and Kotlin](https://docs.fullbleed.dev/guides/java-pdf/) · [PHP](../../README.md#php-and-laravel) · [C#](../../README.md#c-and-net)

## Python

### Make an editable invoice

With [uv](https://docs.astral.sh/uv/), generate an editable invoice in one command.

```sh
uvx fullbleed@2.5.66 demo
```

Open `fullbleed-demo/output/invoice.pdf` and its PNG preview in `output/preview/`.
Change the customer in `data.json` or the total color in `templates/invoice.css`.
Run it again with the same wheel.

```sh
uv run --no-project --with fullbleed==2.5.66 fullbleed-demo/report.py
```

Using pip? In a new virtual environment, run

```sh
python -m pip install fullbleed==2.5.66
python -m fullbleed demo
```

The demo always creates a new folder. For a second copy, use
`python -m fullbleed demo second`.

For a Jinja2 template, [edit an invoice in the browser](https://docs.fullbleed.dev/invoice-generator/)
and choose **Download Python + Jinja2 project**. You can also
[download the sample ZIP](https://docs.fullbleed.dev/assets/invoice-generator/fullbleed-invoice-jinja.zip).
Extract it, open the `fullbleed-invoice-jinja` folder and run `uv run render.py`.
[Edit the template or return PDF bytes in your app](https://docs.fullbleed.dev/guides/jinja2-pdf/).

Using [VS Code, Codex or Claude Code](https://docs.fullbleed.dev/guides/ai-agents/#editor-setup)?
Try the same invoice in chat. Restyle a copy, retrieve the PDF and PNG, and
check the result for page overflow and missing glyphs.

### Installation options

[PyPI](https://pypi.org/project/fullbleed/2.5.66/) and the
[Fullbleed wheel index](https://docs.fullbleed.dev/simple/fullbleed/) offer the
same 16 wheels. For a repeatable build, [pin the wheel hashes in CI](https://docs.fullbleed.dev/getting-started/installation/#pin-a-release-for-ci).

With [Conda](https://docs.fullbleed.dev/conda/), create a separate Python
environment and render the same invoice.

```sh
conda env create --solver libmamba -f https://docs.fullbleed.dev/conda/environment.yml
conda run -n fullbleed-demo fullbleed demo
```

Keep `--solver libmamba` so Conda follows the package link to GitHub Releases.
This leaves your default solver unchanged.
You can also [use the environment in Jupyter](../notebooks/README.md#use-a-conda-kernel-in-jupyter).

### Call the Python API

Run [hello.py](hello.py) with `python hello.py` in this directory to create
`invoice.pdf`. To try it in a different project, copy the code below.

```python
from pathlib import Path

import fullbleed

html = "<h1>Invoice INV-1042</h1><p>Consulting: USD 1,200.00</p>"
css = "@page { size: A4; margin: 20mm; } h1 { color: #175c52; }"
pdf = fullbleed.PdfEngine().render_pdf(html, css)
Path("invoice.pdf").write_bytes(pdf)
```

### Print a folder of images

[Print a folder of PNGs](https://docs.fullbleed.dev/guides/png-contact-sheet/) with file names and dimensions.
[Download the Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.63/fullbleed-2.5.63-contact-sheet.zip) and run
`python render.py --preview` to [see the sample PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.63/fullbleed-2.5.63-contact-sheet.pdf).
Use `python render.py "my images" --output proofs.pdf` for your own folder.

### Tickets and small pages

[Print an A5 packing list with color symbols](../color_glyphs/) using Fullbleed 2.5.65.

[Print a ride itinerary](https://docs.fullbleed.dev/guides/printable-itinerary/) from a short JSON file.
[Download the example](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.62/fullbleed-2.5.62-ride-card.zip),
edit `stops.json` and run `python render.py` to make a one-page A5 card and preview.

Run `python ticket.py` from
this directory with the stable wheel to print a [4 × 6 inch pickup ticket](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.59/pickup.pdf).
[Edit the Python example](ticket.py) or
[compare the layouts in 2.5.58 and 2.5.59](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.59/fullbleed-2.5.59-layouts.html).

### Long invoices and concurrent orders

For a multi-page example, [open the 300-line invoice](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.60/print_run.pdf)
or [download the Python file](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.60/print_run.py) and run `python print_run.py`.
[Change the job list](https://docs.fullbleed.dev/getting-started/quickstart/#long-invoice)
to see how the table and page numbers adjust.

[Print four orders concurrently](https://docs.fullbleed.dev/guides/python-concurrency/)
with one configured engine. [Download the CSV and Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.64/fullbleed-2.5.64-python-threads.zip),
run `python print_orders.py --preview` and use `python check_orders.py` to verify
the 480 rows. [Open a five-page order](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.64/dispatch-41.pdf).
On 2.5.63 or earlier, give each worker its own engine.

## Node.js

With Node.js 22 or newer, run this in a fresh folder.

```sh
npx fullbleed@0.28.0 demo
```

Open `fullbleed-demo/invoice.pdf` or `fullbleed-demo/page-1.png`. In
`fullbleed-demo/invoice.mjs`, change the customer from `Maple & Finch`
to `Rowan & Ash`. Edit `invoice.css` to change the colors. From the folder
where you ran the demo, run the following commands to update both files.

```sh
cd fullbleed-demo
npm install --ignore-scripts
npm start
```

### Rebuild on save

[Download the invoice project](https://docs.fullbleed.dev/assets/node/project.zip)
or [edit your order in the browser](https://docs.fullbleed.dev/assets/json-invoice/index.html)
and choose **Node.js ZIP**. Extract the ZIP, open a terminal in the extracted
folder and run

```sh
npm ci --ignore-scripts
npm run watch
```

Change `customer` in `invoice.json` or a color in `invoice.css`. Save the file
and refresh `output/invoice/invoice.pdf`. Press Ctrl+C to stop.
[See the project files and commands](https://docs.fullbleed.dev/getting-started/node/#rebuild-the-invoice-on-save).

### Other formats

For Tiptap, [edit a draft, save the JSON and print it in Node.js](https://docs.fullbleed.dev/guides/tiptap-pdf/).
For a Word file, [open a DOCX and download the Node.js starter](https://docs.fullbleed.dev/guides/docx-to-pdf/).
For a Markdown file, use
`npx fullbleed@0.28.0 markdown notes.md` to create `notes.pdf`.

For a spreadsheet, `npx fullbleed@0.28.0 csv orders.csv` creates
`orders.pdf`. [Try an editable print room pick list](https://docs.fullbleed.dev/guides/csv-to-pdf/)
or choose the columns and style the table with CSS.

In React, [edit a workshop ticket](https://fullbleed-engine.github.io/fullbleed-node/react/) or
[print your own component](https://docs.fullbleed.dev/guides/react-pdf/#print-an-existing-react-component). Use `PdfDownloadButton` in the browser
or `renderReactPdf` on Node.js with the same JSX and print CSS.

## Rust

The [Rust guide](https://docs.fullbleed.dev/getting-started/rust/) walks through
`FullBleed::builder()` and writing the PDF with `render_to_file`.

[Print the Northstar invoice in Rust](../rust-offline/) with Cargo offline.
The project includes the renderer source and fonts. Edit the HTML and CSS,
then compare the new PDF and PNG preview with your first copy.

Printing logos or scans? [Try the Rust comparison](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.61/fullbleed-2.5.61-png-comparison.zip)
with `cargo run --release -- --png logo.png scan.png` from the extracted folder.
It prints the file size and render time for each PDF with PNG reuse on and off.
[Check which images qualify](https://docs.fullbleed.dev/guides/photos-to-pdf/#png-streams).

## In-memory images in Python and Rust

[Render images from memory](https://docs.fullbleed.dev/guides/bundled-assets/) in Python or Rust.
[Download the tram ticket project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.65/fullbleed-2.5.65-ticket.zip) to print a PDF
and a PNG preview from the same SVG and CSS. The example restricts image reads
to supplied bytes. Ordinary render methods can still load images from disk.
