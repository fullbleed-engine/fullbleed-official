<!-- SPDX-License-Identifier: MIT -->
# Fullbleed PDF Engine
[![PyPI](https://img.shields.io/pypi/v/fullbleed)](https://pypi.org/project/fullbleed/)
[![PyPI Downloads](https://img.shields.io/pypi/dm/fullbleed)](https://pypistats.org/packages/fullbleed)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

**Turn HTML and CSS into PDFs in Python, Go, Rust, JavaScript, PHP and C#.**

Design invoices, reports and print runs with local fonts, tables, page numbers and
repeating headers. Fullbleed runs a Rust layout engine. The Python wheel includes
the engine, fonts and CLI, with no browser or third-party Python dependencies.

[Try your HTML](https://docs.fullbleed.dev/playground/) · [Make an invoice](https://docs.fullbleed.dev/invoice-generator/) · [Print Markdown](https://docs.fullbleed.dev/guides/markdown-pdf/) · [Documentation](https://docs.fullbleed.dev/) · [Release notes](https://github.com/fullbleed-engine/fullbleed-official/releases)

<p>
  <a href="https://docs.fullbleed.dev/assets/showcase/invoice.pdf"><img src="https://docs.fullbleed.dev/assets/showcase/invoice-1.png" width="48%" alt="Northstar Studio invoice rendered by Fullbleed, with serif typography and forest-green tables"></a>
  <a href="https://docs.fullbleed.dev/assets/showcase/report.pdf"><img src="https://docs.fullbleed.dev/assets/showcase/report-1.png" width="48%" alt="Common Ground community report rendered by Fullbleed, with a vector landscape illustration and editorial layout"></a>
</p>

Open either PDF above. [Download the designs, data and fonts](https://docs.fullbleed.dev/examples/)
or [compare HTML/CSS with Python components](https://docs.fullbleed.dev/guides/showcase-authoring/).

## Print from a terminal

[Download the standalone command](packages/fullbleed-print/README.md) or build
it from this checkout with `cargo install --locked --path packages/fullbleed-print`.
Run `fullbleed-print report.html` to create `report.pdf` beside your trusted
HTML file. An existing PDF stays untouched. Or try `fullbleed-print demo`
to get the Northstar invoice above, editable HTML and CSS, and a PNG preview.

[Install with Homebrew or Scoop](https://docs.fullbleed.dev/guides/html-to-pdf-cli/#install-fullbleed-print) ·
[Pipe HTML to PDF with Docker](packages/fullbleed-print/README.md#print-html-with-docker) ·
[Edit a six-stop itinerary](packages/fullbleed-print/README.md#print-a-six-stop-itinerary)

With [Pandoc](https://pandoc.org/installing.html) installed, you can also print
Markdown, DOCX and ODT. Try `fullbleed-print draft.docx report.pdf --preview pages`
or [download an editable field report](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/field-notes.zip).
Fullbleed typesets the content using print CSS, so pagination can change.

Moving from **wkhtmltopdf or Python pdfkit**? [Try a two-page report](https://github.com/fullbleed-engine/fullbleed-official/tree/master/examples/pdfkit_migration)
with your existing page options, then export the equivalent `@page` rules
as editable CSS.

Already have HTML with `<link rel="stylesheet">`? The source build can
[use your local CSS at each link](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/embedded-stylesheets.md#keep-stylesheet-links-in-an-existing-template)
in Rust, Python and the Python CLI. Check for `linked_stylesheets` on your
installed engine before using it.

## Choose your language

[Find a guide by framework or task](https://docs.fullbleed.dev/guides/) or
[see how other projects print receipts and document datasets](https://docs.fullbleed.dev/guides/community-projects/).

| Language | Install | Start here |
| --- | --- | --- |
| Python | `python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.65` | [Quickstart](https://docs.fullbleed.dev/getting-started/quickstart/) · [PyPI](https://pypi.org/project/fullbleed/) |
| Node.js and TypeScript | `npm install fullbleed` | [Invoice project](https://docs.fullbleed.dev/getting-started/node/) · [npm](https://www.npmjs.com/package/fullbleed) |
| Browser JavaScript | `npm install fullbleed` | [Live editor](https://docs.fullbleed.dev/assets/browser-demo/) · [React](https://docs.fullbleed.dev/guides/react-pdf/) · [Vue](https://docs.fullbleed.dev/guides/vue-pdf/) |
| Go | `go get github.com/fullbleed-engine/fullbleed-go@v0.1.0` | [Quickstart](https://docs.fullbleed.dev/getting-started/go/) · [pkg.go.dev](https://pkg.go.dev/github.com/fullbleed-engine/fullbleed-go) |
| Rust | `cargo add fullbleed` | [Quickstart](https://docs.fullbleed.dev/getting-started/rust/) · [crates.io](https://crates.io/crates/fullbleed) |
| PHP and Laravel | [Composer setup](#php-and-laravel) | [Repair ticket](https://docs.fullbleed.dev/guides/php-pdf/) · [PHP package](https://github.com/fullbleed-engine/fullbleed-php) |
| C# and .NET | `dotnet add package FullBleed.DotNet` | [Quickstart](https://docs.fullbleed.dev/getting-started/dotnet/) · [NuGet](https://www.nuget.org/packages/FullBleed.DotNet) |

[![Print PDF with Fullbleed](https://fullbleed-engine.github.io/fullbleed-node/print-pdf.svg)](https://fullbleed-engine.github.io/fullbleed-node/#github=fullbleed-engine/fullbleed-official/blob/master/README.md&theme=field&paper=A4&section=your-first-pdf)
[Print the quickstart](https://fullbleed-engine.github.io/fullbleed-node/#github=fullbleed-engine/fullbleed-official/blob/master/README.md&theme=field&paper=A4&section=your-first-pdf) or [give your own README a print button](https://github.com/fullbleed-engine/fullbleed-node/tree/main/examples/markdown#add-a-print-pdf-badge-to-a-public-github-project).

[Render images from memory](https://docs.fullbleed.dev/guides/bundled-assets/) in Python or Rust.
[Download the tram ticket project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.65/fullbleed-2.5.65-ticket.zip) to print a PDF
and a PNG preview from the same SVG and CSS. The example restricts image reads
to supplied bytes. Ordinary render methods can still load images from disk.

## Your first PDF

To try an existing design, open the [invoice generator](https://docs.fullbleed.dev/invoice-generator/).
Change a line item, download the PDF and export a Python or Node.js project
with your data and styles. Keep the ZIP private if it contains customer details.

### Python

With [uv](https://docs.astral.sh/uv/), generate an editable invoice in one command.

```sh
uvx --default-index https://docs.fullbleed.dev/simple fullbleed@2.5.65 demo
```

Open `fullbleed-demo/output/invoice.pdf` and its PNG preview in `output/preview/`.
Change the customer in `data.json` or the total color in `templates/invoice.css`.
Run it again with the same wheel.

```sh
uv run --no-project --default-index https://docs.fullbleed.dev/simple --with fullbleed==2.5.65 fullbleed-demo/report.py
```

Using [VS Code, Codex or Claude Code](https://docs.fullbleed.dev/guides/ai-agents/#editor-setup)?
Try the same invoice in chat. Restyle a copy, retrieve the PDF and PNG, and
check the result for page overflow and missing glyphs.

Using pip? In a new virtual environment, run

```sh
python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.65
python -m fullbleed demo
```

The [Fullbleed wheel index](https://docs.fullbleed.dev/simple/fullbleed/) links
to the [GitHub release](https://github.com/fullbleed-engine/fullbleed-official/releases/tag/v2.5.65)
and includes SHA-256 hashes. PyPI has older builds while the
[storage request](https://github.com/pypi/support/issues/13657) is open.
The `-i` option applies only to this install.

With [Conda](https://docs.fullbleed.dev/conda/), create a separate Python
environment and render the same invoice.

```sh
conda env create --solver libmamba -f https://docs.fullbleed.dev/conda/environment.yml
conda run -n fullbleed-demo fullbleed demo
```

Keep `--solver libmamba` so Conda follows the package link to GitHub Releases.
This leaves your default solver unchanged.
You can also [use the environment in Jupyter](examples/notebooks/README.md#use-a-conda-kernel-in-jupyter).

The demo always creates a new folder. For a second copy, use
`python -m fullbleed demo second`.

To call the library from your own code, save this as `hello.py` and run
`python hello.py` to create `invoice.pdf` in the current folder.

```python
from pathlib import Path
import fullbleed

html = "<h1>Invoice INV-1042</h1><p>Consulting: USD 1,200.00</p>"
css = "@page { size: A4; margin: 20mm; } h1 { color: #175c52; }"
pdf = fullbleed.PdfEngine().render_pdf(html, css)
Path("invoice.pdf").write_bytes(pdf)
```

[Print an A5 packing list with color symbols](examples/color_glyphs/) using Fullbleed 2.5.65.

[Add fonts and a preview](https://docs.fullbleed.dev/getting-started/quickstart/) or [run a notebook in Colab](https://colab.research.google.com/github/fullbleed-engine/fullbleed-official/blob/master/examples/notebooks/first_invoice.ipynb).

[Print a folder of PNGs](https://docs.fullbleed.dev/guides/png-contact-sheet/) with file names and dimensions.
[Download the Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.63/fullbleed-2.5.63-contact-sheet.zip) and run
`python render.py --preview` to [see the sample PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.63/fullbleed-2.5.63-contact-sheet.pdf).
Use `python render.py "my images" --output proofs.pdf` for your own folder.

[Print a ride itinerary](https://docs.fullbleed.dev/guides/printable-itinerary/) from a short JSON file.
[Download the example](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.62/fullbleed-2.5.62-ride-card.zip),
edit `stops.json` and run `python render.py` to make a one-page A5 card and preview.

For a multi-page example, [open the 300-line invoice](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.60/print_run.pdf)
or [download the Python file](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.60/print_run.py) and run `python print_run.py`.
[Change the job list](https://docs.fullbleed.dev/getting-started/quickstart/#long-invoice)
to see how the table and page numbers adjust.

Need a smaller format? Run `python examples/quickstart/ticket.py` from
this checkout with the stable wheel to print a [4 × 6 inch pickup ticket](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.59/pickup.pdf).
[Edit the Python example](examples/quickstart/ticket.py) or
[compare the layouts in 2.5.58 and 2.5.59](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.59/fullbleed-2.5.59-layouts.html).

[Print four orders concurrently](https://docs.fullbleed.dev/guides/python-concurrency/)
with one configured engine. [Download the CSV and Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.64/fullbleed-2.5.64-python-threads.zip),
run `python print_orders.py --preview` and use `python check_orders.py` to verify
the 480 rows. [Open a five-page order](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.64/dispatch-41.pdf).
On 2.5.63 or earlier, give each worker its own engine.

### Node.js

With Node.js 22 or newer, run this in a fresh folder.

```sh
npx fullbleed@0.18.0 demo
```

Open `fullbleed-demo/invoice.pdf`. The folder also contains a preview,
HTML, CSS and a runnable script. For a Markdown file, use
`npx fullbleed@0.18.0 markdown notes.md` to create `notes.pdf`.

Have a CSV from a spreadsheet? `npx fullbleed@0.18.0 csv orders.csv` creates
`orders.pdf`. [Try an editable print room pick list](https://docs.fullbleed.dev/guides/csv-to-pdf/)
or choose the columns and style the table with CSS.

Working in React? [Edit a workshop ticket](https://fullbleed-engine.github.io/fullbleed-node/react/) or
[print your own component](https://docs.fullbleed.dev/guides/react-pdf/#print-an-existing-react-component). Use `PdfDownloadButton` in the browser
or `renderReactPdf` on Node.js with the same JSX and print CSS.

### Go

With Go 1.25 or newer, run this in a fresh directory.

```sh
go run github.com/fullbleed-engine/fullbleed-go/examples/invoice@v0.1.0
```

Open `fullbleed-demo/invoice.pdf`. The same directory contains a PNG preview,
`invoice.html` and `invoice.css`. [Edit the template, change the customer or
print a batch of letters](https://docs.fullbleed.dev/getting-started/go/). Your Go binary includes the print engine and fonts.

## More quickstarts

### Browser JavaScript

[Try the browser starter](https://docs.fullbleed.dev/guides/browser-pdf/) to render a
PDF inside a Web Worker. The [playground](https://docs.fullbleed.dev/playground/)
lets you open your own HTML, CSS and assets and download a runnable project.

### Rust

The [Rust guide](https://docs.fullbleed.dev/getting-started/rust/) walks through
`FullBleed::builder()` and writing the PDF with `render_to_file`.

[Print the Northstar invoice in Rust](examples/rust-offline/) with Cargo offline.
The project includes the renderer source and fonts. Edit the HTML and CSS,
then compare the new PDF and PNG preview with your first copy.

Printing logos or scans? [Try the Rust comparison](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.61/fullbleed-2.5.61-png-comparison.zip)
with `cargo run --release -- --png logo.png scan.png` from the extracted folder.
It prints the file size and render time for each PDF with PNG reuse on and off.
[Check which images qualify](https://docs.fullbleed.dev/guides/photos-to-pdf/#png-streams).

### PHP and Laravel

Print a bicycle repair ticket with PHP 8.2 or later and Composer 2. In an empty
directory, register the GitHub source and install the PHP library and local renderer.

```sh
composer init --name=example/tickets --no-interaction
composer config repositories.fullbleed vcs https://github.com/fullbleed-engine/fullbleed-php
composer require "fullbleed-engine/fullbleed:0.1.0"
php vendor/bin/fullbleed-install
php vendor/fullbleed-engine/fullbleed/examples/render.php
```

Open `service-ticket.pdf`. [Edit the deposit and reprint the ticket](https://docs.fullbleed.dev/guides/php-pdf/#print-and-edit-the-ticket)
or [queue an invoice from a Laravel Blade view](https://docs.fullbleed.dev/guides/laravel-pdf/).

### C# and .NET

The [C# guide](https://docs.fullbleed.dev/getting-started/dotnet/) includes a designed
invoice, an explicit font and a PNG preview. Use [LINQ and typed components](https://docs.fullbleed.dev/guides/csharp-components/)
to build a document in code.

<a id="compose-documents-in-python"></a>

## Author with reusable components

The stable Python API supports [function components, `class_name` and stylesheets](https://docs.fullbleed.dev/guides/python-components/).
For JavaScript, start with [functions or JSX](https://docs.fullbleed.dev/guides/javascript-components/).

<a id="try-the-python-component-alpha"></a>

### Python release channels

Use the [stable Python install](#your-first-pdf) for HTML/CSS and `fullbleed.ui`.
To try the experimental `fullbleed.components` API in a separate environment,
run `python -m pip install --pre "fullbleed==2.6.0a14"`. The alpha adds named parts,
page bands, styled and unstyled HTML export, and [PDF links](https://docs.fullbleed.dev/guides/pdf-links/).

[Check the alpha status](https://docs.fullbleed.dev/guides/component-status/) · [Install a local fullbleed-2.6.0a14 wheel](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#install)

## Choose your starting point

| Task | Working examples |
| --- | --- |
| Generate invoices from data | [JSON](https://docs.fullbleed.dev/guides/invoices/) · [Bulk CSV invoices](https://docs.fullbleed.dev/bulk-invoice-generator/) |
| Return a PDF from an application | [FastAPI, Flask or Django](https://docs.fullbleed.dev/guides/web-frameworks/) · [Next.js](https://docs.fullbleed.dev/guides/nextjs-pdf/) · [ASP.NET](https://docs.fullbleed.dev/guides/aspnet-pdf/) |
| Export a notebook | [Select cells and print in the browser](https://docs.fullbleed.dev/guides/jupyter-notebook-to-pdf/) · [Python and nbconvert](https://github.com/fullbleed-engine/fullbleed-official/tree/master/packages/fullbleed-notebook) |
| Print a report | [pandas](https://docs.fullbleed.dev/guides/pandas-to-pdf/) · [Page numbers and headers](https://docs.fullbleed.dev/guides/numbered-reports/) |
| Add bookmarks to a PDF | [Open a four-page guide](https://raw.githubusercontent.com/fullbleed-engine/fullbleed-official/master/examples/bookmarks/proof-sheet.pdf) · [Rebuild it with Rust or Python from source](examples/bookmarks/) |
| Publish a documentation site as one PDF | [MkDocs plugin](packages/mkdocs-fullbleed/README.md) · [Offline Python handbook](https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/python-guide.pdf) |
| Batch and verify output | [Compiled templates](https://docs.fullbleed.dev/guides/compiled-batches/) · [Regression tests](https://docs.fullbleed.dev/guides/pdf-regression-ci/) |
| Prepare print and tagged documents | [Print profiles](https://docs.fullbleed.dev/guides/print-output/) · [Accessible showcase](https://docs.fullbleed.dev/guides/accessible-showcase/) |

## Why use Fullbleed?

Fullbleed lays out static HTML and CSS for print. Inspect the final pages,
check text and fonts or compile a template once for a batch of records.
See [CSS coverage and open gaps](https://docs.fullbleed.dev/css-coverage/) and
[measurement details](https://docs.fullbleed.dev/guides/performance/).
Use a browser for live websites or JavaScript-driven layout.
Selecting a PDF profile alone does not establish standards conformance.

[Full usage guide](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md) · [CLI command map](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#cli-command-map) · [Python API](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#python-api-quick-start) · [All examples](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#choose-your-starting-point)

## Agent discovery and integrations

Run `fullbleed agent-manifest --json` to discover the installed runtime.
The [agent guide](https://docs.fullbleed.dev/guides/ai-agents/) covers the
bundled Skill and [MCP integration](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#agent-discovery-and-integrations).

## Get help and contribute

[Ask a question](https://github.com/fullbleed-engine/fullbleed-official/discussions) · [Report a bug](https://github.com/fullbleed-engine/fullbleed-official/issues/new/choose) · [Contribute](https://github.com/fullbleed-engine/fullbleed-official/blob/master/CONTRIBUTING.md) · [Sponsor maintenance](https://docs.fullbleed.dev/support/)

<details>
<summary>Machine-readable CLI reference</summary>

## MACHINE_CONTRACT.v1

```json
{
  "schema": "fullbleed.readme_contract.v1",
  "package": "fullbleed",
  "cli_entrypoint": "fullbleed",
  "dev_cli_entrypoint": "python -m fullbleed_cli.cli",
  "python_module": "fullbleed",
  "json_discriminator": "schema",
  "core_commands": [
    "render",
    "verify",
    "plan",
    "debug-perf",
    "debug-jit",
    "run",
    "finalize",
    "inspect",
    "compliance",
    "doctor",
    "capabilities",
    "assets",
    "cache",
    "init",
    "new"
  ],
  "result_schemas": [
    "fullbleed.render_result.v1",
    "fullbleed.verify_result.v1",
    "fullbleed.plan_result.v1",
    "fullbleed.run_result.v1",
    "fullbleed.inspect_pdf.v1",
    "fullbleed.inspect_pdf_batch.v1",
    "fullbleed.inspect_templates.v1",
    "fullbleed.compose_plan.v1",
    "fullbleed.compliance.v1",
    "fullbleed.capabilities.v1",
    "fullbleed.doctor.v1",
    "fullbleed.assets_list.v1",
    "fullbleed.assets_info.v1",
    "fullbleed.assets_install.v1",
    "fullbleed.assets_verify.v1",
    "fullbleed.assets_lock.v1",
    "fullbleed.cache_dir.v1",
    "fullbleed.cache_prune.v1",
    "fullbleed.init.v1",
    "fullbleed.new_template.v1",
    "fullbleed.new_list.v1",
    "fullbleed.new_search.v1",
    "fullbleed.new_remote.v1",
    "fullbleed.debug_perf.v1",
    "fullbleed.debug_jit.v1",
    "fullbleed.repro_record.v1",
    "fullbleed.error.v1"
  ],
  "artifact_flags": [
    "--emit-manifest",
    "--emit-jit",
    "--emit-perf",
    "--emit-glyph-report",
    "--emit-page-data",
    "--emit-compose-plan",
    "--emit-image",
    "--image-dpi",
    "--deterministic-hash",
    "--repro-record",
    "--repro-check"
  ],
  "fail_on": ["overflow", "missing-glyphs", "font-subst", "budget"],
  "budget_flags": ["--budget-max-pages", "--budget-max-bytes", "--budget-max-ms"],
  "profiles": ["dev", "preflight", "prod"],
  "pdf_version_default": "1.7",
  "known_exit_codes": {
    "0": "success",
    "1": "command-level validation/operational failure",
    "2": "argparse usage error",
    "3": "CLI runtime/input error wrapper"
  }
}
```

</details>

## License

Fullbleed is licensed under the MIT License (`MIT`). Commercial use,
modification, distribution, and use in proprietary software are permitted
subject to the notice-preservation requirement in `LICENSE`.

Cargo and PyPI metadata both declare `MIT`.

- Copyright notice: `COPYRIGHT`
- Third-party notices: `THIRD_PARTY_LICENSES.md`
- Practical licensing guide: `LICENSING.md`

For license information, please visit `fullbleed.dev` or email `info@fullbleed.dev`.

License integrity gate (CI-friendly, no build required):

```bash
python tools/check_license_integrity.py --json
```
