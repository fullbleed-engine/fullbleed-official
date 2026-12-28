<!-- SPDX-License-Identifier: MIT -->
# A Hindi and English event programme

[Open the PDF](programme.pdf) · [Edit the Python source](programme.py)

[![A one-page Jaipur literature festival programme with an open book at sunrise and three sessions listed in Hindi and English](programme.png)](programme.pdf)

This fictional festival uses the Noto Sans font bundled with Fullbleed.
The lettering stays searchable. The illustration is inline SVG, so you
can change the palette and the schedule in one Python file.

## Make your own

Download [programme.py](programme.py) into a new folder. In that folder,
install the package and run the script with the same Python interpreter.

```sh
python -m pip install fullbleed==2.5.66
python programme.py
```

Open `programme.pdf` and `programme.png` in your working directory.
Edit `SESSIONS` to change a time, its Hindi and English titles or the hall
number. Run the script again to replace both files.

## How the text works

The script registers `NotoSans-Regular.ttf` as `Akshar` and selects that
name in CSS. Use ordinary Unicode text in reading order. In `कवि` the short
`ि` belongs to `व` even though it prints to its left. You can search for
`कवि से बातचीत` in the third row.

When one input letter produces several glyphs, the PDF carries the
original text in `ActualText`. Some extractors rely only on the font’s
`ToUnicode` map and can return a different spelling for those letters.
Test the reader your workflow uses if you need character-for-character
recovery.
