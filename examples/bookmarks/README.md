# Build a PDF outline from HTML headings

[Open the four-page proof sheet](https://raw.githubusercontent.com/fullbleed-engine/fullbleed-official/master/examples/bookmarks/proof-sheet.pdf) · [HTML](guide.html) · [Print CSS](guide.css) · [Rust](main.rs)

Open the **Bookmarks** or **Outline** panel in a PDF reader. Expand **Proof
sheet**, then **Read the small print**. Choose **Search the PDF** to jump to
the last check on page 4. The links on the first page give readers a second
way to reach the three chapters.

This example uses the development source on `master`. The published 2.5.65
engine and 2.6.0a14 wheel predate this feature. Older versions can print
the headings without adding bookmarks.

## Try it with Rust

From the repository root, run the example with the checked-in dependency versions.

```sh
cargo run --locked --example bookmarks
```

Open `proof-sheet.pdf` in the current directory. To edit the guide, change
[guide.html](guide.html) or [guide.css](guide.css) and save to a fresh path.

```sh
cargo run --locked --example bookmarks -- revised.pdf
```

## Choose which headings appear

Add `data-fb-bookmarks="headings"` to `body` or `html`. No heading IDs are
required. IDs are useful for [clickable links](../../docs/pdf-links.md).

```html
<body data-fb-bookmarks="headings">
  <h1>Dispatch guide</h1>
  <h2>Packaging</h2>
  <h3 data-fb-bookmark="Labels">Check the shipping label</h3>
  <h2 data-fb-bookmark="">Notes for this edition</h2>
  <h2 style="break-before:page">Returns</h2>
</body>
```

This creates **Dispatch guide** with **Packaging** and **Returns** underneath
it. **Labels** appears inside **Packaging**. The notes still print.

- Headings `h1` through `h6` follow source order. A skipped level attaches to
  the nearest preceding heading of a lower number.
- The label normally comes from the rendered text, including bound values.
  For labels that need different wording or reading order, use
  `data-fb-bookmark="Short title"` on the heading. A blank value skips it.
- To pick just a few headings, leave off the document attribute and give
  those headings explicit labels.
- Each input in a combined job starts a fresh hierarchy. The bookmarks for
  all inputs are visible in the combined PDF. Check the labels and recipients
  before sharing it.

## Try the same files with Python

Use a wheel built from this checkout. From the repository root, run this
code in a Python session.

```python
from pathlib import Path
import fullbleed

folder = Path("examples/bookmarks")
pdf = fullbleed.PdfEngine().render_pdf(
    (folder / "guide.html").read_text(encoding="utf-8"),
    (folder / "guide.css").read_text(encoding="utf-8"),
)
with open("python-proof.pdf", "xb") as output:
    output.write(pdf)
```

A Python component can supply the same heading attribute. Both styled and
unstyled HTML exports preserve it.

```python
from fullbleed.components import Document, Heading, Renderer

document = Document(
    Heading("June 2026", level=1, attrs={"data-fb-bookmark": "June results"})
)
pdf = document.render_pdf(Renderer())
```

## Scope

The renderer adds outlines to ordinary and `tagged` PDFs. Other profiles
omit them. A heading needs a visible position and a nonempty title. For
decorative or image-only headings, use a short text label and verify the
result in your reader. Readers control whether the bookmarks panel opens
automatically.

Bookmarks are PDF navigation. They do not generate a printed table of
contents or establish accessibility conformance. The guide authors its
contents links separately. This example covers rendering HTML directly,
without importing or merging existing PDFs.
