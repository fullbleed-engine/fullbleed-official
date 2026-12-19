<!-- SPDX-License-Identifier: MIT -->
# Fullbleed for Python

Turn HTML and CSS into PDF bytes, or compose a document with Python functions.
The wheel includes the Rust engine, fonts and a command-line tool. Rendering
runs locally without a browser, system PDF utilities or extra Python packages.

[Try your HTML](https://docs.fullbleed.dev/playground/) · [Edit an invoice](https://docs.fullbleed.dev/invoice-generator/) · [Python API](https://docs.fullbleed.dev/engine/pdf-engine/)

## Open your first PDF

```sh
python -m pip install fullbleed
python -m fullbleed demo
```

Open `fullbleed-demo/output/invoice.pdf`. Change the customer in
`fullbleed-demo/data.json` or the colors in `fullbleed-demo/templates/invoice.css`,
then run `python fullbleed-demo/report.py`. The script updates the PDF and
its PNG preview. The demo needs a new folder and leaves existing files alone.

With [uv](https://docs.astral.sh/uv/) you can also start with `uvx fullbleed demo`.
[Follow the invoice walkthrough](https://docs.fullbleed.dev/cli/commands/#demo)
or [try it in VS Code, Codex or Claude Code](https://docs.fullbleed.dev/guides/ai-agents/#editor-setup).

## Generate a PDF from HTML and CSS

Save as `receipt.py` and run `python receipt.py`. The page is 4 × 3 inches.

```python
from pathlib import Path
from fullbleed import PdfEngine

html = """
<p class="studio">NORTHSTAR STUDIO</p>
<h1>Receipt 1042</h1>
<p>3 archival prints</p>
<p class="total">USD 48.00</p>
"""
css = """
@page { size: 4in 3in; margin: 18pt; }
body { margin: 0; font: 12pt Helvetica; color: #173d36; }
p { margin: 4pt 0; }
.studio { border-bottom: 2pt solid #e59c31; padding-bottom: 8pt; }
h1 { font-size: 24pt; margin: 12pt 0 0; }
.total { margin-top: 16pt; padding: 10pt; background: #165348;
         color: white; font-size: 16pt; text-align: right; }
"""
engine = PdfEngine()
pdf = engine.render_pdf(html, css)
Path("receipt.pdf").write_bytes(pdf)
```

`pdf` contains the bytes you can return from a web application.
Pass CSS explicitly. Fullbleed lays out static content and does not run
JavaScript or fetch a linked stylesheet for you.

## Use a Python component instead

In `receipt.py`, keep everything through `engine = PdfEngine()`. Replace the
last two lines with the code below. You can delete the unused `html` string.

```python
from fullbleed.ui import Document, Heading, Paragraph

@Document(styles=css, bootstrap=False)
def Receipt(number, item, total):
    return (
        Paragraph("NORTHSTAR STUDIO", class_name="studio"),
        Heading("Receipt ", number, level=1),
        Paragraph(item),
        Paragraph(total, class_name="total"),
    )

order = Receipt("1042", "3 archival prints", "USD 48.00")
Path("receipt.pdf").write_bytes(order.render_pdf(engine))
```

`class_name="total"` selects the `.total` rule in the stylesheet passed to
`@Document`. [Learn about components and styles](https://docs.fullbleed.dev/guides/python-components/).

## Build a complete document

- [Download invoice and report templates](https://docs.fullbleed.dev/examples/) with HTML, CSS, data and fonts.
- [Return PDFs from FastAPI, Flask and Django](https://docs.fullbleed.dev/guides/web-frameworks/) or [compile one template for many records](https://docs.fullbleed.dev/guides/compiled-batches/).
- [Check PDFs in CI](https://docs.fullbleed.dev/guides/pdf-regression-ci/) and [review CSS coverage](https://docs.fullbleed.dev/css-coverage/).

[Documentation](https://docs.fullbleed.dev/) · [Source and issues](https://github.com/fullbleed-engine/fullbleed-official) · [Support Fullbleed](https://docs.fullbleed.dev/support/) · [MIT license](https://github.com/fullbleed-engine/fullbleed-official/blob/master/LICENSE)
