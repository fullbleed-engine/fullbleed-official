# A tagged notice from Python components

This small example uses the published Fullbleed **2.5.52** package. It describes
a fictional library event, with headings, a captioned schedule, column headers
and a list. The content is authored as Python components in `notice.py`.

Use Python 3.10 or newer. From this directory, install the published wheel and run:

```bash
python -m pip install --only-binary=:all: -r requirements.txt
python notice.py
```

Open `output/notice.pdf` and `output/notice_page1.png`. Generation also writes
HTML, CSS, reading-order and structure traces, font diagnostics, and verification
reports into `output/`. Fonts come from the installed package.

## Change the content and styles

Edit `WORKSHOPS` to change the schedule. `ColumnHeader` gives each table header
column scope; keep the column labels meaningful when changing the data.
Keep the document title and `lang` appropriate for the content, and use heading
levels to describe the document's structure.

`class_name="intro"` assigns an HTML class to a paragraph. The `.intro` selector
in `STYLES` applies its font size. Other selectors, such as `h1` and `th, td`,
style the corresponding elements. Underscores in CSS property names become
hyphens: `font_size` becomes `font-size`. Styles do not replace semantic tags.

`Notice().to_html()` exports a complete HTML document. In this API, styles are
emitted separately with `Notice().to_css()`; `Notice().root.to_html()` returns
the body fragment. The accessibility renderer uses the latter two and writes
`notice.html` with a link to `notice.css` in the output folder.

## Check the final artifact

`AccessibilityEngine` requests PDF/UA-1 output. Its seed checks and a successful
render are limited evidence, not an accessibility certification. This example
does not supply manual-assessment claims to the verifier; its conformance status
continues to require manual review.

Use the installed inspector for the exact generated PDF:

```bash
python -m fullbleed inspect pdf output/notice.pdf --json
```

For a separate standards check, install [veraPDF](https://docs.verapdf.org/install/)
and run its PDF/UA-1 profile, for example:

```bash
verapdf --format json -f ua1 output/notice.pdf
```

Review reading order, content, contrast, and the final page with the assistive
technology your audience uses. Any edits produce a new artifact that needs its
own review. The guide and downloadable evidence at
[docs.fullbleed.dev/accessibility/overview/](https://docs.fullbleed.dev/accessibility/overview/)
describe the checks performed on the published specimen and their limits.
