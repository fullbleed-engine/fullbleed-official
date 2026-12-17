# Compare a WeasyPrint template with Fullbleed

Two PDFs can have the same page count and put an item on different sheets.
Try it with a 24-line stock transfer. Find item **0356** in the first comparison,
then check the same item after a one-point change to the bottom margin.

If you downloaded the [example ZIP](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.53/fullbleed-2.5.53-weasyprint-review.zip),
extract it and open `sample/before/review.html`. Select the line for **Binding
posts, nickel** to jump to its other page. Try **Wipe** to slide between the
renders and **Changes** to highlight different pixels. Compare with
`sample/after/review.html`. Both reports work offline with JavaScript enabled.

## Run the example

Use Python 3.10 or later in a fresh virtual environment. From this directory,
install the pinned comparison tools and run the first example.

```sh
python -m pip install -r requirements.txt
python review.py weasyprint.pdf --html transfer.html --require-each "Studio transfer" --out before
```

The first command that renders a PDF **exits with code 1 on purpose**. Open
`before/review.html`. The reference fits 15 rows on page one. Fullbleed 2.5.53
fits 14. Both repeat the table header. Now add the single rule in `fit.css`.

```sh
python review.py weasyprint.pdf --html transfer.html --css fit.css --require-each "Studio transfer" --out after
```

Open `after/review.html`. The page text now matches and the command exits with
code 0. Look at the footers and the last row of each page. There are still
visible differences. At 96 dpi in the supplied comparison, changed pixels went
from 4.99% to 5.28% on page one and 46.09% to 5.42% on page two.
This adjustment is specific to this document.

The included `weasyprint.pdf` is a real WeasyPrint 70.0 render of the synthetic
`transfer.html`. Both renderers used Fullbleed's bundled Noto Sans Regular.
WeasyPrint is only needed if you want to rebuild the reference. In a separate
environment with WeasyPrint 70.0 and Fullbleed 2.5.53, run `python reference.py`.
It writes `regenerated.pdf` in the current directory and refuses to overwrite it.
Your reference can vary with the font and rendering environment.

## Try your own report

Save a trusted, fully populated UTF-8 HTML file from your application and its
approved PDF, using the same sample data. Keep local assets relative to the HTML
file. Pass one `--font` per face, including bold and italic where used. Explicit
fonts replace the sample default. You can also compare two existing PDFs.

```sh
python review.py approved.pdf --html report.html --css print.css --font Regular.ttf --font Italic.ttf
python review.py approved.pdf --pdf proposed.pdf --require-each "Packing list"
python review.py approved.pdf --pdf approved.pdf --max-diff 0
```

Each run creates a new `pdf-review-*` directory unless you specify a **new**
directory with `--out`. It contains `review.html`, `checks.json` and, when
rendering HTML, `candidate.pdf`. Keep the directory private. The standalone
viewer contains page images and may contain document text. Only use trusted
files. For long reports, start with a few representative pages. The viewer
keeps all page images in memory, with a 16-megapixel limit per page.

## Read the results

- **0** means the selected checks passed. Review the pictures before accepting
  a new baseline. **1** means a comparison flagged a problem. **2** indicates
  an argument or input error.
- Checks cover page counts, dimensions (0.01 pt tolerance), raster sizes and
  per-page text. Text comparison normalizes Unicode to NFC and collapses
  whitespace. Pages without extractable text fail. Movement hints require a
  complete line that occurs once in each document. Repeated labels can still
  differ without a hint.
- `--require-each` checks for a case-sensitive phrase on every candidate page
  and looks for pixel variation inside its text rectangle. It can flag off-page
  or invisible text. Another mark in the rectangle can satisfy the check.
  Verify visibility, reading order and overlap yourself.
- Missing glyphs reported by Fullbleed fail HTML runs. Comparing existing PDFs
  cannot reconstruct that report. The JSON records document hashes and package
  versions.
- **Changes** marks every different RGB pixel. Pixel differences are informational
  unless `--max-diff PERCENT` sets a limit per page. Use `--dpi` to change
  resolution. Pin fonts, package versions and resolution when setting limits.
  Antialiasing alone can change the score. Unequal image sizes disable the
  overlay. No check certifies accessibility or print conformance.
