# Build one PDF from a Sphinx project

Add a printable handbook to a Sphinx site. Run the `fullbleed` builder
in the same environment as your documentation. It follows the root
toctree, prints each chapter on a fresh page and adds clickable contents
and PDF bookmarks. There is no LaTeX, browser or system font setup.

[Read Soundwalk (PDF)](https://github.com/fullbleed-engine/fullbleed-official/releases/download/sphinx-fullbleed-v0.1.0/soundwalk.pdf) ·
[Download the editable Sphinx project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/sphinx-fullbleed-v0.1.0/soundwalk.zip) ·
[See the source files](example/) ·
[Release checksums](https://github.com/fullbleed-engine/fullbleed-official/releases/download/sphinx-fullbleed-v0.1.0/SHA256SUMS)

## Build your first handbook

Use Python 3.11 or later, Sphinx 8.2 or 9 and a platform with a
[Fullbleed wheel](https://pypi.org/project/fullbleed/#files).
From a project where `docs/conf.py` exists, run

```sh
python -m pip install "https://github.com/fullbleed-engine/fullbleed-official/releases/download/sphinx-fullbleed-v0.1.0/sphinx_fullbleed-0.1.0-py3-none-any.whl"
python -m sphinx -W -b fullbleed docs _build/print
```

Open `_build/print/handbook.pdf`. Sphinx discovers the installed builder
through its entry point. You can leave `conf.py` alone. If you use
Sphinx make mode, `sphinx-build -M fullbleed docs _build` puts the PDF
in `_build/fullbleed/`. Keep running the HTML builder for your website.

To try the example, unpack `soundwalk.zip` and run
`python -m sphinx -W -b fullbleed soundwalk _build/print` beside the
extracted `soundwalk` directory. Edit `soundwalk/field/meter.rst`,
swap two entries in `soundwalk/index.rst` and rebuild. Follow a contents
link and click the chapter number to get back. The chart is included.
[Its generator](example/make_chart.py) uses synthetic data.

## Print a different edition

For a single build, add `-D fullbleed_paper=Letter` after the command.
For a shared style, set the options you need in `conf.py`.

```python
fullbleed_title = "Operator guide"
fullbleed_paper = "Letter"
fullbleed_filename = "operators.pdf"
fullbleed_css = "print.css"
```

Create `print.css` next to `conf.py`. These rules follow the
[default stylesheet](src/sphinx_fullbleed/print.css).

```css
.edition, .cover { background: #16372e; }
.edition, .chapter { border-top-color: #f3b658; }
@page { @bottom-left { content: "OPERATIONS"; } }
```

| Option | Default | Purpose |
| --- | --- | --- |
| `fullbleed_title` | Sphinx `project` | Set the cover and PDF title. `author` and `release` appear below it when supplied. |
| `fullbleed_filename` | `handbook.pdf` | Choose a single PDF filename within the build directory. |
| `fullbleed_paper` | `A4` | Use A4 or Letter. |
| `fullbleed_cover_image` | Empty | Supply a PNG or JPEG path relative to the documentation source directory. |
| `fullbleed_css` | Empty | Load a UTF-8 stylesheet relative to the configuration directory. |
| `fullbleed_fonts` | `[]` | Add local font paths relative to the configuration directory. Select their family in your CSS. |

## What makes it onto the page

- The builder follows local toctree entries in depth-first order, including hidden trees. Each document appears once. Pages outside that tree stay out. A page with just a title and a toctree contributes its children without an empty chapter.
- Keep the source in reStructuredText or enable `myst_parser` for Markdown as usual. Use `.. only:: fullbleed` for print instructions and `.. only:: html` for interactive material. Ordinary paragraphs, headings, lists, notes, code blocks, API signatures, simple tables, figures and captions have print styles.
- Sphinx resolves domain references. Chapter links, section links, Python object references and HTTP(S) links become PDF links when their targets and text positions can be located. An unmatched link stays text. Bookmarks use the source titles.
- Use local PNG and JPEG images within the source tree. For a remote image, data URL or other format, give the image descriptive alt text. The builder uses that text in its place. Raw HTML is skipped. Equations print as source. Complex tables, custom directives and web widgets need visual review.
- The PDF has a separate print design. The builder rebuilds it as a single document and measures the page numbers again after changes. A render error leaves the previous PDF in place. Treat a nonzero Sphinx exit status as a failed build and publish only after success.

Build only projects you trust. Sphinx runs Python configuration and
extensions, including any code imported by autodoc.

## Develop the builder

This package is optional. It uses the released Python engine and adds
no dependencies to `pip install fullbleed`. From this directory, install
in a fresh virtual environment and test the installed entry point.

```sh
python -m pip install . pytest pypdfium2 myst-parser
python -I -m pytest -q tests
```

The [tests](tests/test_builder.py) exercise Sphinx quickstart and autodoc,
Markdown, multi-page contents, incremental edits, PDF destinations, printed
images, custom paper, HTML output and failure handling.
