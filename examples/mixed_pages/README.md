# A portrait summary with a landscape appendix

[Open the three-page PDF](finch-valley.pdf) · [Edit the Python source](trails.py)

Finch Valley is a fictional trail network. Its annual summary uses a page-bottom
footnote, an inline SVG illustration and a chart of monthly crossings. The
appendix prints all 36 sites and 432 readings in one wide table. The header
repeats on the second sheet of the table.

## Run the stable example

[Download the Python project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.69/fullbleed-2.5.69-finch-valley.zip) and extract the ZIP.
In a Python 3.10+ virtual environment, run these commands beside `trails.py`.

```sh
python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.69
python trails.py
```

In the [2.5.69 PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.69/finch-valley.pdf), look for the printed
page number after the appendix title. Page 2 starts at site A01 and page 3
ends at F06. For a quick edit, change the first value in `season` from 41 to
42. Run again and check that the annual total rises from 525,551 to 526,094.

## Reproduce this checkout's clickable link

Use a [wheel built from this checkout](../../CONTRIBUTING.md). Earlier builds
including 2.5.68 can draw content below the first page when a footnote precedes
a page break. From the repository root, run

```sh
python examples/mixed_pages/trails.py
```

Open `finch-valley.pdf` in the current directory. The appendix link on the
first page should take you to the January through December headings on page
two. Site F06 should be visible at the end of page three.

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
