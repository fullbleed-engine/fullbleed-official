# A portrait summary with a landscape appendix

[Open the three-page PDF](finch-valley.pdf) · [Edit the Python source](trails.py)

Finch Valley is a fictional trail network. Its annual summary uses a page-bottom
footnote, an inline SVG illustration and a chart of monthly crossings. The
appendix prints all 36 sites and 432 readings in one wide table. The header
repeats on the second sheet of the table.

## Run the example

With Python 3.10 or later, run these commands in the directory containing
[`trails.py`](trails.py). Use 2.5.69 or newer. In earlier builds, a footnote
before a page break can push later rows below the page.

```sh
python -m pip install --no-index --only-binary=:all: --find-links https://github.com/fullbleed-engine/fullbleed-official/releases/expanded_assets/v2.5.69 fullbleed==2.5.69
python trails.py
```

Open `finch-valley.pdf` in the current directory. The appendix entry on
the first page should say 2. Turn to page two for the January through
December headings and page three for site F06. In 2.5, the page number
is a printed reference. The PDF has no clickable link.

## Change the data or the page size

Replace `counts()` with your own 36 rows of twelve positive monthly counts.
`AREAS` lists the six areas in order, with six sites per area. The chart, peak
month and annual total all use those same rows.

The print stylesheet gives the table its own page size.

```css
@page { size: A4; margin: 54pt 42pt 48pt }
@page ledger { size: A4 landscape }
.ledger { page: ledger }
.note { float: footnote }
```

The table sits in `<section class="ledger" id="monthly">`. Its single
`<thead>` repeats across page breaks. The summary uses
`target-counter(attr(href), page)` to look up the appendix page after layout.
To change the paper size, edit the two `size` declarations together.

The [pagination tests](../../tests/test_fullbleed_footnote_pagination.py)
check both the text and its position. A PDF text extractor can still find
rows outside the visible page.
