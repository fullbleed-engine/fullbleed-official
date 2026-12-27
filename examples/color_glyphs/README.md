# Print an A5 packing list with color symbols

[Open the one-page PDF](packing-list.pdf) · [Edit the HTML and CSS](packing_slip.py) · [Check the measurements](verification.json)

<a href="packing-list.pdf"><img src="packing-list.png" width="420" alt="A Kestrel packing list with a parcel in the heading, a green check beside the count and a receipt beside the exchange instructions"></a>

## Print your own packing list

Use a fresh Python environment and run this command from the repository root.

```sh
python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.65
```

Download [Noto-COLRv1.ttf](https://raw.githubusercontent.com/googlefonts/noto-emoji/v2.051/fonts/Noto-COLRv1.ttf) from [Noto Emoji v2.051](https://github.com/googlefonts/noto-emoji/releases/tag/v2.051). The example reads the file locally. It does not need a system installation. Pass its path as the first argument.

```sh
python examples/color_glyphs/packing_slip.py ./Noto-COLRv1.ttf my-slip.pdf
```

The output path must be new. Change the destination and quantities in `HTML` or adjust the ink and spacing in `CSS`. Keep the written status next to its symbol so readers can understand the document even when their text extractor omits an icon.

## How it works

The script registers the font once. Only the spans or cells with the `icon` class select it.

```python
from fullbleed import PdfEngine

engine = PdfEngine(font_files=["Noto-COLRv1.ttf"])
pdf = engine.render_pdf(
    '<p><span class="icon">📦</span> Parcel 1 of 1</p>',
    '.icon { font: 24pt "Noto Color Emoji" }',
)
```

The writer draws each supported glyph as vector paths in a reusable PDF form and keeps the original Unicode mapping. The font program can then omit the color tables. On Windows with Python 3.11, the source build produced the 23,951-byte PDF in this folder. The [2.5.65 wheel](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.65/build-checks.json) produced a [23,917-byte PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.65/packing-list.pdf) with all three symbols visible. The same font and script produced a 4,995,708-byte PDF with Fullbleed 2.5.64, where the three symbols were blank. File size depends on the font and the symbols you choose.

MuPDF and pypdf extracted all three symbols from the new PDF. PDFium rendered them but omitted them from extracted text. Line breaks can also differ across readers. Check the generated page visually.

See [color font support and limits](../../docs/font-registration.md#color-symbols) before choosing other symbols or a different font.
