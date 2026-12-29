# PDF reports from Quarto

Write a Quarto document once. Run `quarto render` to get a self-contained
HTML report and a PDF with the same figures, captions and tables.
The `fullbleed-html` format uses Quarto for execution and cross-references.
A Python post-render script prints the finished HTML with Fullbleed and its
bundled fonts. The PDF step runs locally without TeX or a browser.

[Open the two-page report](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/report.pdf) ·
[See the Python analysis](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/analysis.pdf)

![Field notes comparing two evening temperature readings, with a line chart and three measurements](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/report-1.png)

## Try a report

Use [Quarto](https://quarto.org/docs/get-started/) 1.11.10 and an active
Python 3.11 virtual environment. Start in an empty folder. Like other Quarto
projects, the template runs local code. Review the [project settings](_quarto.yml)
and [print script](_extensions/fullbleed/print_report.py) before accepting.

```sh
quarto use template https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/fullbleed-quarto.zip
```

Or extract the [report ZIP](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/fullbleed-quarto.zip).
Use the ZIP URL for `quarto use template` and `quarto add`. Quarto
1.11.10 unpacks direct URL downloads as ZIPs. To use the tarball,
download it first and pass its local path to Quarto.

In the directory with `_quarto.yml`, run

```sh
python -m pip install -r requirements.txt
quarto render
```

Open `_output/report.pdf` and `_output/report.html`. Change the author in
[report.qmd](report.qmd), then render again. The data and the SVG in this
first example are illustrative and edited separately. Try the next example
for a figure that updates from a CSV.

## Calculate a report with Python

Extract the [Python project ZIP](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/fullbleed-quarto-python.zip)
into a different folder. Run the same two commands there. Its requirements
include a Jupyter kernel and Matplotlib. If several Python versions are present,
point Quarto at the active environment before rendering. In PowerShell use
`$env:QUARTO_PYTHON = (Get-Command python).Source`. In bash or zsh, use
`export QUARTO_PYTHON="$(command -v python)"`.

[analysis.qmd](analysis/analysis.qmd)
reads [readings.csv](analysis/readings.csv) and computes the chart, differences
and summary each time.

Edit the last reading in the CSV from `22.4` to `20.4` and run `quarto render`.
Open `_output/analysis.pdf`. Both the peak and the final temperature gap should
now read **5.6 °C**. The observations are synthetic.

## Use the format in an existing project

In the project root, install the extension and Python binding.

```sh
quarto add https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-quarto-v0.1.0/fullbleed-quarto.zip
python -m pip install fullbleed==2.5.66
```

Merge these options into `_quarto.yml`. Keep existing post-render scripts
in the list if you have any. Choose a dedicated build directory. Each render
replaces the corresponding PDF there. Avoid combining another PDF format
with the same output name.

```yaml
project:
  type: default
  output-dir: _output
  post-render:
    - python _extensions/fullbleed/print_report.py
format: fullbleed-html
```

Save this as `brief.qmd` and run `quarto render brief.qmd`. If the document
specifies a format in its front matter, use `format: fullbleed-html` there.

```markdown
---
title: Friday field notes
series: Orchard survey
---

## West plot

We counted **42** seedlings in the west plot.

::: {.finding}
The west plot had the highest count.
:::

{{< pagebreak >}}

## Next visit

Repeat the count after the first rain.
```

Open `_output/brief.pdf`. The project hook processes the files listed by
Quarto for that render and skips HTML from unrelated formats. Installing
the HTML format alone gives you the HTML output. The project hook adds the PDF.

## Style and scope

- Edit [style.css](_extensions/fullbleed/style.css) for the A4 page size,
  margins, page numbers, colors, tables and `.finding` block. Keep a copy of
  changes before updating the extension. The [template](_extensions/fullbleed/report.html)
  supports a title, subtitle, series, byline, date and abstract.
- Keep `embed-resources` enabled. Use local PNG, JPEG or SVG figures for
  offline work. Quarto may fetch remote resources when it prepares the HTML.
  Use trusted inputs and give interactive charts a static export.
- Check your figures, glyphs and page breaks. Fullbleed 2.5.66 renders the
  supported print CSS and static content. Browser interactions and clickable
  cross-references remain in the HTML. Equations use Pandoc's plain math mode.
- The post-render step uses `python` from your PATH. Run
  `python -m pip show fullbleed` in the same terminal to check your environment.
  For code cells, `quarto check jupyter` shows which Python Quarto selected.
- If the render fails, a previous PDF may still be present. Check the command
  exit status before distributing a file.

## Develop and verify

From this directory in a checkout, run `python -m unittest -v test_reports`
after installing `requirements.txt`. Run `python bundle.py dist` to package
both projects. To exercise the packaged examples, run

```sh
python -m pip install -r analysis/requirements.txt pypdf==6.19.0
python verify.py proof
```

Use a fresh output folder for `proof`. The check installs the archives with
Quarto from a local archive and a loopback server, reads the PDFs with pypdf, renders page previews, tests an existing
project and changes an input in each example.

[MIT license](LICENSE)
