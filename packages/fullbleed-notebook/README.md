# Jupyter notebook to PDF

Turn a saved `.ipynb` into a report on your own machine. Keep the code for a review or hide it for readers. Fullbleed prints the Markdown, saved text, simple data tables and embedded charts without starting a kernel, a browser or a TeX process.

[One-page report](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/harbor.pdf) · [Two pages with code](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/harbor-code.pdf) · [Download the same notebook](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/harbor.ipynb)

## Export your first notebook

Use a fresh Python 3.11 environment. Install this optional package from its GitHub release. If you have this repository checked out, `python -m pip install ./packages/fullbleed-notebook` also works from the repository root.

```sh
python -m pip install "https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/fullbleed_notebook-0.1.0-py3-none-any.whl"
fullbleed-notebook harbor.ipynb --no-input
fullbleed-notebook harbor.ipynb -o review.pdf
```

The first export writes `harbor.pdf` next to the notebook. The second includes the code in `review.pdf`. The standalone command refuses to replace files unless you add `--force`. For a single export with uv, use this instead of installing the package into your environment.

```sh
uvx --from "https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/fullbleed_notebook-0.1.0-py3-none-any.whl" fullbleed-notebook harbor.ipynb --no-input
```

The [sample source](https://github.com/fullbleed-engine/fullbleed-official/blob/master/packages/fullbleed-notebook/examples/harbor.ipynb) contains simulated ferry boardings, a saved Matplotlib chart and a pandas table. You can print it without pandas or Matplotlib installed. To rerun its cells yourself, use a Python kernel with pandas 2.1 or later and Matplotlib.

## Use nbconvert

Install in the same environment that runs Jupyter. Restart any running Jupyter server after installation.

```sh
python -m pip install "fullbleed-notebook[jupyter] @ https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/fullbleed_notebook-0.1.0-py3-none-any.whl"
jupyter nbconvert --to fullbleed --no-input --output-dir reports harbor.ipynb
```

This writes `reports/harbor.pdf`. Standard nbconvert file replacement rules apply. Use a fresh output directory to protect earlier reports. Run trusted notebooks separately, save their outputs, then export. The exporter rejects `--execute`. Use `--FullbleedExporter.paper=Letter`, `--FullbleedExporter.no_output=True`, `--FullbleedExporter.strict=True` or `--FullbleedExporter.math=True` to configure it.

## Use Python

```python
import json
from pathlib import Path
from fullbleed_notebook import Options, render_pdf

notebook = json.loads(Path("harbor.ipynb").read_bytes())
pdf = render_pdf(notebook, Options(paper="Letter", no_input=True, strict=True))
with Path("letter.pdf").open("xb") as report:
    report.write(pdf)
```

## Choose what gets printed

- The default is A4. Choose `--paper Letter` for US Letter. `--no-prompt` hides execution numbers. `--no-output` hides saved results, including errors and streams.
- Tag a cell `remove-cell` to skip it. For code, use `remove-input` or `remove-output` to skip one part. Collapsing a cell in an editor does not remove it. Read the PDF before sharing. Printed output and Markdown may contain private data even when code is hidden.
- The exporter reads nbformat 4. It can print only what you saved. For a missing plot, save a PNG or JPEG representation in the cell or use a Markdown attachment. Linked images are skipped. Links print as labels. Raw HTML in Markdown prints literally.
- Rich outputs use an embedded picture, a simple HTML table, Markdown or a plain text alternative. Fullbleed rebuilds flat text tables up to 10 columns and 500 rows. Interactive widgets, JavaScript, arbitrary HTML, SVG and table styles are outside this format. Export those as static pictures or text first.
- Use `--strict` to stop on unsupported output, missing image and glyph warnings. Otherwise the exporter emits `ExportWarning` for these cases. Strict mode cannot detect unsaved results, truncation by pandas, or stale outputs.
- For dollar-delimited formulas, install `"fullbleed-notebook[math] @ https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-notebook-v0.1.0/fullbleed_notebook-0.1.0-py3-none-any.whl"` with pip and add `--math`. This draws the Matplotlib MathText subset as images. Without this option Markdown formulas remain source text.
- Use trusted inputs and a trusted Jupyter configuration. The standalone command reads up to 64 MiB. Reports accept up to 2,000 cells and 250 single-frame pictures, with limits of 16 megapixels per picture, 40 megapixels total and 48 MiB of re-encoded PNGs. For larger notebooks, split the report before printing.

## Run the package checks from source

From this directory, install `python -m pip install ".[jupyter,math]" pytest pypdf pypdfium2` in a clean environment. Then run `python -I -m pytest tests`. The tests exercise the installed entry points and compare the sample PDFs. [The workflow](https://github.com/fullbleed-engine/fullbleed-official/actions/workflows/notebook.yml) also rasterizes both versions and checks the plotted colors.
