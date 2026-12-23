# Export a MkDocs site as one PDF

Add a download to a documentation site. A clean `mkdocs build` creates a
single PDF with searchable text, a numbered contents page and bookmarks.
Read the whole site offline or publish a shorter edition for a workshop.

[Open the four-page handbook](https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/handbook.pdf) ·
[Download the MkDocs project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/print-room.zip) ·
[Read five Fullbleed guides in one PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/python-guide.pdf)

## Try the example

Use a fresh Python 3.10+ virtual environment. Install the released plugin
wheel. It brings in MkDocs 1.6, Fullbleed and the print helpers.

```sh
python -m pip install "https://github.com/fullbleed-engine/fullbleed-official/releases/download/mkdocs-fullbleed-v0.1.0/mkdocs_fullbleed-0.1.0-py3-none-any.whl"
```

Unzip the example and run `python -m mkdocs build --strict` in the folder
containing `mkdocs.yml`. Open `site/handbook.pdf`. Click **Review** on the
first page, then **Back to contents** on the last page. Change the title
in `mkdocs.yml` or the navy ink in `press.css` and build again.

To use the same engine version as the downloadable examples, install
`python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.60`
before installing the plugin. This index supplies the engine only.

## Add a PDF to an existing site

Install the wheel in the environment that builds your docs. Keep your other
plugins. Place `fullbleed` after the plugins that change article content.

```yaml
plugins:
  - search
  - fullbleed:
      download_label: Download the handbook
```

Run `python -m mkdocs build --strict`. Deploy the site directory as usual.
Every included article gets a link to the same `handbook.pdf`.
Leave out `download_label` to add that link yourself. The plugin stays off
during `mkdocs serve`. Use a clean build for the PDF so that unchanged
chapters are present.

## Choose chapters and style the book

By default the plugin includes published Markdown pages in navigation order,
once each. Use the source paths from your own `nav` to choose a smaller
set or a different order. These paths work in the example project.

```yaml
plugins:
  - search
  - fullbleed:
      title: Pickup tickets
      subtitle: Counter staff edition
      output_path: downloads/tickets.pdf
      download_label: Get the ticket guide
      pages:
        - guide/ticket.md
        - guide/checks.md
      paper: Letter
      toc_depth: 2
      extra_css: press.css
```

- `output_path` is relative to `site_dir`. Use letters, numbers, hyphens,
  underscores and dots in path components. Keep this path free of other assets.
- `paper` accepts `A4` (default) or `Letter`. `title` defaults to `site_name`.
  The subtitle is optional. `toc_depth: 1` lists chapters. Use `2` to include
  second-level headings. Bookmarks include both levels in either mode.
- `extra_css` points to a print stylesheet relative to `mkdocs.yml`.
  It follows the built-in rules. Use `.cover`, `.entry`, `.subentry`,
  `.chapter`, `.reference`, `pre` and `th` to change the design.
  Pass a list of local font paths under `font_files`, then select their
  family names in CSS. The package uses bundled fonts by default.
- `enabled: false` skips the PDF and the download link. An element with
  `data-fullbleed-skip` is omitted from the PDF only. Anything in the HTML
  site, including skipped text, can still be public.

## What prints

Fullbleed lays out the rendered article HTML with print CSS. The plugin
keeps headings, lists, code, tables, common admonitions and text from
Material tabs. It strips screen styles, scripts and controls. It uses
local JPEG and PNG files known to MkDocs. Remote images become their
alt text. Export interactive charts as local images first.

The contents uses measured page positions. If a title wraps and changes
page numbers the plugin lays out the book again. It fails if the numbers
do not settle, a chapter is missing, a local image is unavailable or the
engine reports missing glyphs.

pypdf adds bookmarks and links using Fullbleed’s text positions. Links
in simple paragraphs and headings can jump to another printed chapter
or heading. Set `site_url` to keep relative links to other published
pages. HTTP and HTTPS links open in the reader's browser. Image links,
complex table cells and labels whose text cannot be matched exactly can
remain inactive. Always inspect the finished PDF, especially wide tables,
long code lines and any custom CSS.

Build trusted projects. The plugin runs in the same process as your other
MkDocs plugins. It does not run JavaScript, capture the website theme or
require a browser, TeX or system fonts. Use a separate environment if your
site needs different dependency versions. The PDF is for ordinary reading
and printing. No PDF/UA or archival conformance is implied.

## Develop from source

From `packages/mkdocs-fullbleed` in the engine checkout, install a local
build and run the tests.

```sh
python -m pip install . pytest pypdfium2==5.14.0
python -I -m pytest tests -q
python -I -m mkdocs build --strict -f example/mkdocs.yml
python -I tests/check_sample.py example/site/handbook.pdf
```

The last check saves independently rendered pages, links and file hashes
under `example/site/proof`. Keep your own work outside the generated site.
MkDocs cleans that directory on the next build.
