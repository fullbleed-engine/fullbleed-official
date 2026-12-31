<!-- SPDX-License-Identifier: MIT -->
# Keep the right heading on every page

Print a five-page shorebird survey from 120 fictional observations.
The first four pages are portrait A4. The last one turns to landscape to
compare the two sites and explain how the counts work.

[Open the PDF](shorebirds.pdf) · [Edit the Python source](survey.py) ·
[Get the example ZIP](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.68/fullbleed-2.5.68-shorebirds.zip)

<a href="shorebirds.pdf"><img src="inlet.png" width="440" alt="North inlet field log with a shorebird at sunrise and the first 27 readings"></a>

## Try it

Extract the example ZIP into a new directory. With Python 3.10 or newer,
run these commands there. The 2.5.68 wheel contains the engine and font.

```sh
python -m pip install --no-index --only-binary=:all: --find-links https://github.com/fullbleed-engine/fullbleed-official/releases/expanded_assets/v2.5.68 fullbleed==2.5.68
python survey.py
```

Open `shorebirds.pdf`. The first two pages belong to **North inlet** and the
next two to **Salt flats**. The page number advances through both sites
and the summary. Find `N-060` on page 2 and `S-060` on page 4.

Change the first Dunlin count from `23` to `24` in `OBSERVATIONS` and run
the script again. It replaces the PDF. On page 1 the 06:30 change for
Dunlin becomes `-7`. On page 5 the 06:00 total increases from 251 to 252.

## Let the print layout choose the breaks

A site is one `section` containing a heading and a long table. Its
`data-site` value supplies the running header.

```css
.chapter { string-set: site attr(data-site); }
@page {
  @top-right { content: string(site, first-except); }
}
```

On a chapter's first page the large heading identifies the site.
`first-except` leaves the small header empty on that page. The table can
continue across a page break without assigning its site name again.
Its `thead` repeats the column labels.

The recap uses `page: recap` with `@page recap { size: A4 landscape; }`.
Three spans in the last paragraph use `float: footnote` and
`footnote-display: inline` in separate CSS rules. The renderer packs
consecutive notes onto a line and reserves another line when needed.
Set `margin-right: 0.5em` on the note spans to separate the end of one
note from the next number. The margin counts toward the width of the row.

[![Landscape summary with counts for six scans, site highs and a peak column](summary.png)](shorebirds.pdf)

The [regression test](../../tests/test_fullbleed_shorebirds.py) reads the
saved PDF. It checks the page sizes, each header, the order of all record
IDs, the totals and all three notes.
