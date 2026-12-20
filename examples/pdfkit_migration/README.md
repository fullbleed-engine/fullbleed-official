# Move a static wkhtmltopdf job to Fullbleed

Start with one trusted report. This example accepts a subset of the
[wkhtmltopdf options](https://wkhtmltopdf.org/usage/wkhtmltopdf.txt) and
[Python pdfkit](https://pypi.org/project/pdfkit/) calls. It uses Fullbleed to
lay out the HTML and never starts wkhtmltopdf. For a live page, a login flow
or JavaScript, keep using a browser.

## Try the two-page field report

Run these commands beside `report.html` in an environment with Python 3.10+
and a supported Fullbleed wheel. The example pins 2.5.55 for Windows,
macOS and Linux.

```sh
python -m pip install fullbleed==2.5.55
python fullbleed_pdfkit.py -s A5 -T 13 -R 13 -B 16 -L 13 --footer-right "Page [page] / [topage]" report.html survey.pdf
```

Or run the second command with `uv run` in place of `python`.
Open `survey.pdf`. Page one should show the shoreline and a total of 57.
Page two should show a change of +6 and the footer “Page 2 / 2”.
Change the output name on a second run. Use `-` for stdin or stdout
in a binary-safe pipeline.

### Python

Put [fullbleed_pdfkit.py](fullbleed_pdfkit.py) beside your program.
For the calls below you can keep the existing `pdfkit` name.

```python
from pathlib import Path
import fullbleed_pdfkit as pdfkit

options = {
    "page-size": "A5",
    "margin-top": "13mm",
    "margin-right": "13mm",
    "margin-bottom": "16mm",
    "margin-left": "13mm",
    "footer-right": "Page [page] / [topage]",
}
html = Path("report.html").read_text(encoding="utf-8")
pdf = pdfkit.from_string(html, False, options=options)
assert pdf.startswith(b"%PDF-")
pdfkit.from_file("report.html", "field-notes.pdf", options=options)
```

Omit the output path or pass `False` to get bytes. A new file returns `True`.
Existing files raise `FileExistsError`. Pass `css="custom.css"` or a list of
paths to either function. Supply only one HTML file or one string at a time.

### Keep the CSS and remove the adapter

You can translate page settings with just the Python standard library.
Save the UTF-8 output of this command as `print.css`.

```sh
python fullbleed_pdfkit.py -s A5 -T 13 -R 13 -B 16 -L 13 --footer-right "Page [page] / [topage]" --print-css
```

```css
@page {
  size: A5 portrait;
  margin: 13mm 13mm 16mm 13mm;
  @bottom-right { content: "Page " counter(page) " / " counter(pages); font-size: 10pt; }
}
```

In Python, `pdfkit.page_css(options)` returns the same string.
With [Fullbleed Print](https://github.com/fullbleed-engine/fullbleed-official/tree/master/packages/fullbleed-print)
installed, run `fullbleed-print report.html final.pdf --css print.css`.
The HTML and CSS are now the complete recipe for this report.

## What carries over

| Input | How to use it |
| --- | --- |
| `-s`, `--page-size` | A3, A4 (default), A5, Letter or Legal |
| `-O`, `--orientation` | Portrait (default) or Landscape |
| `-T`, `-R`, `-B`, `-L` | `--margin-top`, `--margin-right`, `--margin-bottom`, `--margin-left`. Use mm, cm, in, pt or px. Bare numbers mean mm. Each defaults to 10mm. |
| `--header-left` through `--header-right` | Plain text at left, center or right. Allow enough margin for a 10pt label. |
| `--footer-left` through `--footer-right` | Same three positions. Both headers and footers accept `[page]` and `[topage]`. |
| `--user-style-sheet FILE` | Repeat for several files. Use `css=` in Python. |
| `--encoding UTF-8`, `--quiet`, `--print-media-type`, `--disable-javascript` | Accepted for existing commands. The adapter already uses UTF-8 and static print layout with no progress output. |

Use long option names with or without `--` in the Python dictionary.
Put `None` for a flag. Unrecognized options raise an error. Move
`pdfkit-*` meta settings into the dictionary, remove `configuration=`
and replace linked stylesheets with `css=`. Avoid conflicting `@page` rules.

## Check your own template

1. Save a PDF with your current renderer. Use trusted, local HTML and CSS
   only. Both renderers can read local files. The adapter provides no sandbox.
2. Keep relative `<img src>` paths beside the HTML file. For a string or
   stdin, images resolve from the working directory. CSS paths are relative
   to the working directory. Inline assets in CSS when moving a template.
3. Render a fresh PDF. Check page breaks, fonts, table rows, images, totals
   and page numbers against the old one. The two engines size text and
   graphics differently. This example bundles no browser, cookies, script
   execution, external stylesheet loading, covers or table-of-contents mode.
4. For a visual comparison, [review the saved PDFs side by side](https://github.com/fullbleed-engine/fullbleed-official/tree/master/examples/weasyprint_migration).

The survey data is fictional. The adapter is example code you can copy and
edit under the repository's [MIT license](https://github.com/fullbleed-engine/fullbleed-official/blob/master/LICENSE).
