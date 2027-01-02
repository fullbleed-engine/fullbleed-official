<!-- SPDX-License-Identifier: MIT -->
# A Hindi and English event programme

[Open the PDF](programme.pdf) · [Edit the schedule](programme.py)

[![A Jaipur literature festival programme with an open book at sunrise and three sessions in Hindi and English](programme.png)](programme.pdf)

[Download the editable project](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.72/fullbleed-2.5.72-hindi-programme.zip) · [Check what a PDF reader copies](https://docs.fullbleed.dev/guides/hindi-pdf/#copy-text)

## Print your programme

Use Python 3.10 or newer in a fresh environment. Open a terminal in the
folder containing `programme.py`. Install the wheel and run the example.

```sh
python -m pip install --no-index --only-binary=:all: --find-links https://github.com/fullbleed-engine/fullbleed-official/releases/expanded_assets/v2.5.72 fullbleed==2.5.72
python programme.py
```

Open `programme.pdf` and search for **मुंबई**. The 12:30 session is
*Stories from Mumbai* in Hall 02. Copy the first title into a text editor.
It should match **विद्यार्थी कवि सम्मेलन**, including र्.

Edit `SESSIONS` to change the time, titles and room for each event.
Run the script again to replace the PDF and PNG preview. The illustration
is inline SVG. The script registers the bundled Noto Sans font as
`Akshar` and uses that name in CSS. Keep Hindi text in Unicode reading
order. In `कवि`, the short `ि` follows `व` in the source and prints to
its left.

## Check your vocabulary

A page can look right even when a PDF reader returns a different word.
This programme gave identical 144 dpi previews on Fullbleed 2.5.71 and
2.5.72 on Windows. In pypdf 7.4.2 the number of exactly recovered session
titles went from four to six. PDFium recovered all six on both versions.

The optional test below prints words to new PDFs in memory, then checks
the words in both readers. The reader packages are only needed for this
test. Run it with the included examples or replace `phrases.txt` with a
UTF-8 file of your own, one short phrase per line.

```sh
python -m pip install pypdf==7.4.2 pypdfium2==5.16.1
python -X utf8 hindi_roundtrip.py
python -X utf8 hindi_roundtrip.py phrases.txt
```

The script reports any mismatches and exits with code 1 when it finds one.
Check the exact words, font and reader you use in production.
