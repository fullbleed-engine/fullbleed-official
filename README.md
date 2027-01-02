<!-- SPDX-License-Identifier: MIT -->
# Fullbleed PDF Engine
[![PyPI](https://img.shields.io/pypi/v/fullbleed)](https://pypi.org/project/fullbleed/)
[![PyPI Downloads](https://img.shields.io/pypi/dm/fullbleed)](https://pypistats.org/packages/fullbleed)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

**Generate PDFs from HTML and CSS.** Fullbleed is a Rust engine for print layout.
Render locally with bundled fonts, from a single ticket to a batch of invoices.

**[Edit this ticket](https://docs.fullbleed.dev/playground/#ticket)** · [Open the PDF](https://docs.fullbleed.dev/assets/playground/ticket.pdf) · [Make an invoice](https://docs.fullbleed.dev/invoice-generator/) · [Free PDF tools](https://docs.fullbleed.dev/tools/) · [More examples](#choose-your-starting-point) · [Docs](https://docs.fullbleed.dev/)

<a href="https://docs.fullbleed.dev/playground/#ticket"><img src="https://docs.fullbleed.dev/assets/playground/ticket.png" width="576" alt="Paper &amp; Ink letterpress workshop ticket with a red and blue flower and an orange seat stub. Saturday at 10:30 AM in Studio 4, seat 08."></a>

Choose **Select seat 08**, type `09` and choose **Render PDF**.
[Download the edited design as a Python or Node.js project](https://docs.fullbleed.dev/guides/playground-walkthrough/#edit-a-workshop-ticket).

## Try an invoice in one command

Pick one command and run it in a fresh folder. Each demo creates a PDF,
a PNG preview and the files you need to change the design.

**Python with [uv](https://docs.astral.sh/uv/)**

```sh
uvx fullbleed@2.5.66 demo
```

Open `fullbleed-demo/output/invoice.pdf`.
[Edit the data and print again](examples/quickstart/#make-an-editable-invoice).
Using [Jinja2](https://docs.fullbleed.dev/guides/jinja2-pdf/)?
[Download the invoice template, CSS and sample data](https://docs.fullbleed.dev/assets/invoice-generator/fullbleed-invoice-jinja.zip).

**Node.js 22 or newer**

```sh
npx fullbleed@0.28.0 demo
```

Open `fullbleed-demo/invoice.pdf`.
[Customize the HTML and CSS](examples/quickstart/#nodejs).
To rebuild the PDF on save, [download the invoice project](https://docs.fullbleed.dev/assets/node/project.zip)
and [start the watcher](https://docs.fullbleed.dev/getting-started/node/#rebuild-the-invoice-on-save).

[Python](#python) · [Node.js](#nodejs) · [Rust](#rust) · [Go](#go) · [Browser](#browser-javascript) · [Java and Kotlin](https://docs.fullbleed.dev/guides/java-pdf/) · [Ruby](#ruby-and-rails) · [PHP](#php-and-laravel) · [C#](#c-and-net) · [CLI](#print-from-a-terminal)

## Your first PDF

For a minimal example, make this smaller ticket with a few lines of code.
The CSS `@page` rule sets the paper size to 4 × 2 inches.

<a href="examples/quickstart/workshop.pdf"><img src="examples/quickstart/workshop.png" alt="Workshop ticket for Paper &amp; Ink, Saturday at 10:30 in Studio 4, seat 08" width="336"></a>

[Open the PDF](examples/quickstart/workshop.pdf) or [edit the source in the playground](https://docs.fullbleed.dev/playground/#code-v1-eNpNj8FOwzAQRH9llUqciGInbZXaUcQRxKEVOXCgHOzaTSwSr-UYIUD8O3YDiD1Zs7Pzxk9ZI9vH_cN9d7s_NIVsm4G2B-G0hysxOQ539qUpotaJAJSwikABXXhVBmGdnjrqpM6usxsneg2fMJsPzWBtLJTGcpiE741lQODraCWq92j50zg4oZSxPYOSuMBBolfa5wEdg50LMONoFKx0vTlVW360sMwZbWBAy-QQds5n7c2ZwwlH9AxWtK7oencBRtqvKnRVlxGZjvM3bfohZkgcVTIO9F-vTcwl8bep0YK62Kpt4i2on6ISQ8ApVokbJeZBx7Ds-RsuCWpA).
For shared source, review the code and choose **Render PDF**.
To run it locally, pick a language below. Each run replaces `ticket.pdf`
in the current folder.

### Python

Install Fullbleed in a Python 3.10+ environment. [Wheel downloads](https://github.com/fullbleed-engine/fullbleed-official/releases/tag/v2.5.66) are available for offline installs.

```sh
python -m pip install fullbleed==2.5.66
```

Save this as `workshop.py` and run `python workshop.py`.

```python
from pathlib import Path
import fullbleed

html = "<b>WORKSHOP</b><h1>Paper &amp; Ink</h1>Sat 10:30 / Studio 4 / Seat 08"
css = """@page { size: 4in 2in; margin: 0 }
body { margin: 0; padding: 20pt; border-top: 9pt solid #e85c36;
       font: 12pt sans-serif; color: #183149 }
b { color: #ae3820; font-weight: bold }
h1 { margin: 5pt 0 10pt; font: bold 36pt serif; border-bottom: 1pt dashed }"""
pdf = fullbleed.PdfEngine().render_pdf(html, css)
Path("ticket.pdf").write_bytes(pdf)
```

### Node.js

Use Node.js 22 or later. For rich text, [open a Tiptap draft in the browser](https://fullbleed-engine.github.io/fullbleed-node/tiptap/)
or [print saved JSON in Node.js](https://docs.fullbleed.dev/guides/tiptap-pdf/).

```sh
npm install fullbleed
```

Save this as `workshop.mjs` and run `node workshop.mjs`.

```javascript
import { writeFile } from 'node:fs/promises';
import { renderPdf } from 'fullbleed';

const html = '<b>WORKSHOP</b><h1>Paper &amp; Ink</h1>Sat 10:30 / Studio 4 / Seat 08';
const css = `@page { size: 4in 2in; margin: 0 }
body { margin: 0; padding: 20pt; border-top: 9pt solid #e85c36;
       font: 12pt sans-serif; color: #183149 }
b { color: #ae3820; font-weight: bold }
h1 { margin: 5pt 0 10pt; font: bold 36pt serif; border-bottom: 1pt dashed }`;
const { pdf } = await renderPdf({ html, css });
await writeFile('ticket.pdf', pdf);
```

### Rust

```sh
cargo new paper
cd paper
cargo add fullbleed
```

Replace `src/main.rs` with this code and run `cargo run`.

```rust
use fullbleed::FullBleed;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let html = "<b>WORKSHOP</b><h1>Paper &amp; Ink</h1>Sat 10:30 / Studio 4 / Seat 08";
    let css = "@page { size: 4in 2in; margin: 0 }
body { margin: 0; padding: 20pt; border-top: 9pt solid #e85c36;
       font: 12pt sans-serif; color: #183149 }
b { color: #ae3820; font-weight: bold }
h1 { margin: 5pt 0 10pt; font: bold 36pt serif; border-bottom: 1pt dashed }";
    let engine = FullBleed::builder().build()?;
    engine.render_to_file(html, css, "ticket.pdf")?;
    Ok(())
}
```

## Choose your language

| Language | Install | Start here |
| --- | --- | --- |
| Python | `python -m pip install fullbleed==2.5.66` | [Quickstart](https://docs.fullbleed.dev/getting-started/quickstart/) · [PyPI](https://pypi.org/project/fullbleed/) |
| Node.js and TypeScript | `npm install fullbleed` | [Invoice project](https://docs.fullbleed.dev/getting-started/node/) · [npm](https://www.npmjs.com/package/fullbleed) |
| Browser JavaScript | `npm install fullbleed` | [Live editor](https://docs.fullbleed.dev/assets/browser-demo/) · [React](https://docs.fullbleed.dev/guides/react-pdf/) · [Vue](https://docs.fullbleed.dev/guides/vue-pdf/) |
| Go | `go get github.com/fullbleed-engine/fullbleed-go@v0.1.0` | [Quickstart](https://docs.fullbleed.dev/getting-started/go/) · [pkg.go.dev](https://pkg.go.dev/github.com/fullbleed-engine/fullbleed-go) |
| Rust | `cargo add fullbleed` | [Quickstart](https://docs.fullbleed.dev/getting-started/rust/) · [crates.io](https://crates.io/crates/fullbleed) |
| Java and Kotlin | [Maven or Gradle](https://docs.fullbleed.dev/guides/java-pdf/#add-fullbleed-to-an-application) | [Invoice and Spring Boot](https://docs.fullbleed.dev/guides/java-pdf/) · [Java package](https://github.com/fullbleed-engine/fullbleed-java) |
| Ruby and Rails | [Gemfile setup](#ruby-and-rails) | [ERB and Action Mailer](https://docs.fullbleed.dev/guides/ruby-rails-pdf/) · [Ruby package](https://github.com/fullbleed-engine/fullbleed-ruby) |
| PHP and Laravel | [Composer setup](#php-and-laravel) | [Repair ticket](https://docs.fullbleed.dev/guides/php-pdf/) · [PHP package](https://github.com/fullbleed-engine/fullbleed-php) |
| C# and .NET | `dotnet add package FullBleed.DotNet` | [Quickstart](https://docs.fullbleed.dev/getting-started/dotnet/) · [NuGet](https://www.nuget.org/packages/FullBleed.DotNet) |

The Python wheel includes the engine, fonts and CLI. You can also
[make an invoice in Colab](https://colab.research.google.com/github/fullbleed-engine/fullbleed-official/blob/master/examples/notebooks/first_invoice.ipynb)
or [add a PNG preview](https://docs.fullbleed.dev/getting-started/quickstart/).

[Find a guide by framework or task](https://docs.fullbleed.dev/guides/) or
[see how other projects print receipts and document datasets](https://docs.fullbleed.dev/guides/community-projects/).

## Choose your starting point

Try the [invoice generator](https://docs.fullbleed.dev/invoice-generator/).
Edit a line item and download the PDF. You can also export the data and
styles as a Python or Node.js project. Keep customer details private.

<p>
  <a href="https://docs.fullbleed.dev/assets/showcase/invoice.pdf"><img src="https://docs.fullbleed.dev/assets/showcase/invoice-1.png" width="48%" alt="Northstar Studio invoice rendered by Fullbleed, with serif typography and forest-green tables"></a>
  <a href="https://docs.fullbleed.dev/assets/showcase/report.pdf"><img src="https://docs.fullbleed.dev/assets/showcase/report-1.png" width="48%" alt="Common Ground community report rendered by Fullbleed, with a vector landscape illustration and editorial layout"></a>
</p>

Open either PDF above. [Download the designs, data and fonts](https://docs.fullbleed.dev/examples/)
or [compare HTML/CSS with Python components](https://docs.fullbleed.dev/guides/showcase-authoring/).

| Task | Working examples |
| --- | --- |
| Start from a complete project | [Editable invoices, orders and tickets](examples/quickstart/) · [Templates and assets](https://docs.fullbleed.dev/examples/) |
| Set Hindi and English together | [Festival programme with a bundled font](examples/hindi_programme/) · [PDF](examples/hindi_programme/programme.pdf) · [Check copied words](https://docs.fullbleed.dev/guides/hindi-pdf/#copy-text) |
| Print a long table with section headings and footnotes | [Five-page survey](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.68/shorebirds.pdf) · [Editable Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.68/fullbleed-2.5.68-shorebirds.zip) · [How it works](https://github.com/fullbleed-engine/fullbleed-official/tree/v2.5.68/examples/shorebirds) |
| Switch from portrait to landscape | [Three-page report](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.69/finch-valley.pdf) · [Editable Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.69/fullbleed-2.5.69-finch-valley.zip) · [How it works](examples/mixed_pages/) |
| Print delivery slips from HTML | [Three stops](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.70/north-loop.pdf) · [Edit the HTML and CSS](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.70/fullbleed-2.5.70-delivery-slips.zip) |
| Speed up deeply nested HTML | [Two-page Python example](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.71/deep_document.py) · [Timing and output checks](https://docs.fullbleed.dev/guides/performance/#nested-templates) |
| Check PDF file size | [Compare three pairs of PDFs](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.70/fullbleed-2.5.70-size-comparison.zip) · [Size and text checks](https://docs.fullbleed.dev/guides/pdf-size/) |
| Print fractions and square roots | [MathML and KaTeX guide](https://docs.fullbleed.dev/guides/mathml-pdf/) · [Worksheet PDF](examples/mathml/pendulum.pdf) |
| Print a file | [HTML](#print-from-a-terminal) · [Word (DOCX)](https://docs.fullbleed.dev/guides/docx-to-pdf/) · [Markdown](https://docs.fullbleed.dev/guides/markdown-pdf/) · [CSV](https://docs.fullbleed.dev/guides/csv-to-pdf/) |
| Generate invoices from data | [JSON](https://docs.fullbleed.dev/guides/invoices/) · [Bulk CSV invoices](https://docs.fullbleed.dev/bulk-invoice-generator/) |
| Return a PDF from an application | [FastAPI, Flask or Django](https://docs.fullbleed.dev/guides/web-frameworks/) · [Next.js](https://docs.fullbleed.dev/guides/nextjs-pdf/) · [ASP.NET](https://docs.fullbleed.dev/guides/aspnet-pdf/) |
| Stop a slow PDF job | [Python worker with a timeout, byte limits and separate images per request](examples/isolated_worker/) |
| Export a notebook | [Select cells and print in the browser](https://docs.fullbleed.dev/guides/jupyter-notebook-to-pdf/) · [Python and nbconvert](https://github.com/fullbleed-engine/fullbleed-official/tree/master/packages/fullbleed-notebook) |
| Print a report | [pandas](https://docs.fullbleed.dev/guides/pandas-to-pdf/) · [Page numbers and headers](https://docs.fullbleed.dev/guides/numbered-reports/) |
| Add bookmarks to a PDF | [Open a four-page guide](https://raw.githubusercontent.com/fullbleed-engine/fullbleed-official/master/examples/bookmarks/proof-sheet.pdf) · [Rebuild it with Rust or Python from source](examples/bookmarks/) |
| Render a Quarto report as HTML and PDF | [Quarto format and Python analysis](packages/fullbleed-quarto/README.md) |
| Build one PDF from a Sphinx toctree | [Sphinx builder and Soundwalk guide](packages/sphinx-fullbleed/README.md) |
| Publish a documentation site as one PDF | [MkDocs plugin](packages/mkdocs-fullbleed/README.md) · [Offline Python handbook](https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/python-guide.pdf) |
| Batch and verify output | [Compiled templates](https://docs.fullbleed.dev/guides/compiled-batches/) · [Regression tests](https://docs.fullbleed.dev/guides/pdf-regression-ci/) |
| Prepare print and tagged documents | [Print profiles](https://docs.fullbleed.dev/guides/print-output/) · [Accessible showcase](https://docs.fullbleed.dev/guides/accessible-showcase/) |

<a id="compose-documents-in-python"></a>

## Author with reusable components

The stable Python API supports [function components, `class_name` and stylesheets](https://docs.fullbleed.dev/guides/python-components/).
For JavaScript, start with [functions or JSX](https://docs.fullbleed.dev/guides/javascript-components/).

<a id="try-the-python-component-alpha"></a>

### Python release channels

The [PyPI quickstart](#your-first-pdf) uses 2.5.66 for HTML/CSS and `fullbleed.ui`.
To [copy Hindi text](https://docs.fullbleed.dev/guides/hindi-pdf/#copy-text) or render
[deeply nested HTML](https://docs.fullbleed.dev/guides/performance/#nested-templates), install
[2.5.72](https://github.com/fullbleed-engine/fullbleed-official/releases/tag/v2.5.72) from the Fullbleed wheel index.
It also includes [smaller PDFs with searchable bold text](https://docs.fullbleed.dev/guides/pdf-size/),
[mixed page sizes](examples/mixed_pages/) and [render timeouts](examples/isolated_worker/).

```sh
python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.72
```

To try the experimental `fullbleed.components` API in a separate environment,
run `python -m pip install --pre "fullbleed==2.6.0a14"`. The alpha adds named parts,
page bands, styled and unstyled HTML export, and [PDF links](https://docs.fullbleed.dev/guides/pdf-links/).

[Check the alpha status](https://docs.fullbleed.dev/guides/component-status/) · [Install a local fullbleed-2.6.0a14 wheel](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#install)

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

## More quickstarts

### Go

With Go 1.25 or newer, run this in a fresh directory.

```sh
go run github.com/fullbleed-engine/fullbleed-go/examples/invoice@v0.1.0
```

Open `fullbleed-demo/invoice.pdf`. The same directory contains a PNG preview,
`invoice.html` and `invoice.css`. [Edit the template, change the customer or
print a batch of letters](https://docs.fullbleed.dev/getting-started/go/). Your Go binary includes the print engine and fonts.

### Browser JavaScript

[Try the browser starter](https://docs.fullbleed.dev/guides/browser-pdf/) to render a
PDF inside a Web Worker. The [playground](https://docs.fullbleed.dev/playground/)
lets you open your own HTML, CSS and assets and download a runnable project.

In React, [edit a workshop ticket](https://fullbleed-engine.github.io/fullbleed-node/react/) or
[print your own component](https://docs.fullbleed.dev/guides/react-pdf/#print-an-existing-react-component). Use `PdfDownloadButton` in the browser
or `renderReactPdf` on Node.js with the same JSX and print CSS.

### Ruby and Rails

Add this line to your `Gemfile` with Ruby 3.2 or newer. It scopes the
[Fullbleed gem source](https://fullbleed-engine.github.io/fullbleed-ruby/) to this package.

```ruby
gem "fullbleed-pdf", "0.1.0", source: "https://fullbleed-engine.github.io/fullbleed-ruby/"
```

Run `bundle install`. Save this as `print.rb` and run `bundle exec ruby print.rb`
to write `walk.pdf` in the current directory.

```ruby
require "fullbleed-pdf"

html = "<style>h1 { color: #356a69 }</style><h1>Winter sky walk</h1>"
pdf = Fullbleed::PDF.render(html, max_pages: 1)
File.binwrite("walk.pdf", pdf)
```

[Download an editable observatory pass](https://github.com/fullbleed-engine/fullbleed-ruby/releases/download/v0.1.0/observatory-pass.zip)
or [serve a Rails download and attach it in Action Mailer](https://docs.fullbleed.dev/guides/ruby-rails-pdf/).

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

## Why use Fullbleed?

Fullbleed lays out static HTML and CSS for print. Inspect the final pages,
check text and fonts or compile a template once for a batch of records.
See [CSS coverage and open gaps](https://docs.fullbleed.dev/css-coverage/) and
[measurement details](https://docs.fullbleed.dev/guides/performance/).
Use a browser for live websites or JavaScript-driven layout.
Selecting a PDF profile alone does not establish standards conformance.

[Full usage guide](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md) · [CLI command map](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#cli-command-map) · [Python API](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#python-api-quick-start) · [All examples](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#choose-your-starting-point)

[![Print PDF with Fullbleed](https://fullbleed-engine.github.io/fullbleed-node/print-pdf.svg)](https://fullbleed-engine.github.io/fullbleed-node/#github=fullbleed-engine/fullbleed-official/blob/master/README.md&theme=field&paper=A4&section=your-first-pdf)
[Print the quickstart](https://fullbleed-engine.github.io/fullbleed-node/#github=fullbleed-engine/fullbleed-official/blob/master/README.md&theme=field&paper=A4&section=your-first-pdf) or [give your own README a print button](https://github.com/fullbleed-engine/fullbleed-node/tree/main/examples/markdown#add-a-print-pdf-badge-to-a-public-github-project).

## Agent discovery and integrations

Run `fullbleed agent-manifest --json` to discover the installed runtime.
The [agent guide](https://docs.fullbleed.dev/guides/ai-agents/) covers the
bundled Skill and [MCP integration](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/usage.md#agent-discovery-and-integrations).

## Get help and contribute

[Ask a question](https://github.com/fullbleed-engine/fullbleed-official/discussions) · [Report a bug](https://github.com/fullbleed-engine/fullbleed-official/issues/new/choose) · [Contribute](https://github.com/fullbleed-engine/fullbleed-official/blob/master/CONTRIBUTING.md) · [Sponsor maintenance](https://docs.fullbleed.dev/support/)

[Try your HTML](https://docs.fullbleed.dev/playground/) · [Release notes](https://github.com/fullbleed-engine/fullbleed-official/releases)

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
