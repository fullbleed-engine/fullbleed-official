# Golden Suite

This suite validates the component-driven examples created from `fullbleed init`
and treated as a contract for engine-safe primitives/selectors.

## Coverage

- `acme_invoice` (scaffolded component example)
- `bank_statement` (scaffolded component example)
- `coastal_menu` (component showcase example)

## Pending canary enrollment

The repository now also includes accessibility-focused canary examples that are
intended for future golden enrollment once baselines are generated and the suite
contract is extended:

- `examples/semantic_table_a11y_canary/report.py`
- `examples/signature_accessibility_canary/report.py`

These canaries emit both component-mount validation JSON and `A11yContract`
validation JSON and are good candidates for Sprint 6/7 golden expansion.

For scaffolded examples, the suite enforces:

- Component mount validation is clean (`ok: true`, no warnings/failures)
- Missing glyphs/overflow/CSS warnings/known-loss/html-asset warnings are zero
- CSS layer safety contract is clean:
  - `unscoped_selector_count == 0`
  - `no_effect_declaration_count == 0`

For all examples, the suite also verifies:

- PDF hash
- Per-page PNG hash set
- Checked-in PNG baselines under `goldens/expected/png/<case>/`

## Commands

Generate expected artifacts/hashes:

```bash
python goldens/run_golden_suite.py generate
```

Verify against expected artifacts/hashes:

```bash
python goldens/run_golden_suite.py verify
```

Use a specific interpreter/venv:

```bash
python goldens/run_golden_suite.py --python .venv_engine/Scripts/python.exe verify
```

Run a subset:

```bash
python goldens/run_golden_suite.py --cases acme_invoice,bank_statement verify
```

## Reviewed baseline changes

The shaped-text alignment update changes the bank statement and coastal
menu. The Acme invoice PDF and preview are byte-identical to the parent.
Across 18 transactions, the amount and balance moved horizontally to align
their right edges. On page one, the spread of right edges measured with
PyMuPDF 1.26.5 (`get_texttrace`) fell from 1.364pt to 0.036pt for amounts
and from 0.870pt to 0.034pt for balances. The menu's `$24` price moved
right by 0.188pt and its tagline by 0.090pt. Page counts, vertical positions
and the text extracted by Fullbleed, pypdf, PDFium and PyMuPDF stayed the
same. The validation reports changed only in `bytes_written`. See
`tests/test_fullbleed_shaped_alignment.py` for direct and batch controls.

The 2.5.30 inline line-height correction moves only Acme's large heading up
0.75 points. Its 54px Inter, weight 800, `line-height: 1` baseline is now 72pt,
matching a Chrome 155 saved PDF using the same bundled font. At the golden's
144-DPI size, all changed pixels lie within `(69, 82, 542, 148)` on the
1224-by-1584 page. The remaining invoice content and the bank-statement and
coastal-menu baselines are unchanged. The installed inline-line-height gate
also retains independent controls for this font size and weight.

The navigation and inline-shaping update refreshes Acme and bank-statement
baselines after reviewing the same authored HTML/CSS with the published alpha,
the source candidate, and an independent Chromium 153 print reference. Text,
vertical glyph positions, and page counts remain unchanged. Acme changes 791
pixels: nine invoice-number glyphs move left by 0.025pt, and the four glyphs in
`(8%)` move left by 0.904pt because the preceding word now advances by its shaped
width. With Inter's default axes fixed at `opsz=14, wght=400`, the tax label's
maximum relative horizontal glyph error against the browser reference falls
from 0.924pt to 0.020pt.

The bank statement changes 1,664 pixels in its three contact rows. Their 58 text
glyphs move horizontally by at most 0.048pt as intrinsic widths use shaped
advances; page two remains byte-identical. The other golden case is unchanged.
This is a review of these specific spacing changes, not a claim that the full
examples match browser layout. CI retains the generated PDFs, previews, and
diagnostics even when a golden comparison fails.

The Standard 14 measurement correction refreshes only the coastal-menu baseline.
Its title is painted in Times-Roman, but the old paragraph heuristic used
0.6em per character when sizing and centering its table cells. Independent
MuPDF font metrics put the second title line's centered offset at 65.526pt;
the candidate uses 65.501pt, reducing the previous 27.761pt error to 0.025pt.
The title rises 18pt and the following right-panel content rises 14.25pt.
Text, fonts, font sizes, page count, and the left and center panels are unchanged.
All 65,293 changed pixels lie in the right panel, within `(1708, 262, 2352, 1026)`
on the 2448-by-1224 preview. Acme and both bank-statement pages remain unchanged.
These relative alignment and reviewed layout changes do not establish full
browser parity or correct the title table's existing absolute placement.

The table-cell baseline correction refreshes the bank statement's first page.
Middle alignment centers the logical line box and rounds the final baseline
to the CSS pixel grid. Compared with the preceding `7017b38` baseline, the
three header contact rows move down 0.06pt, 0.18pt, and 0.30pt respectively.
This moves 58 text glyphs and seven SVG paths; other glyph origins and vector
path extents remain unchanged. The change affects 2,670 preview pixels,
confined to `(904, 88, 1150, 191)` on the 1224-by-1584 first page. Text,
fonts, page count, and page dimensions are unchanged; the second page's
preview remains byte-identical. Both first-page images were visually reviewed.

The installed-wheel examples were rendered into isolated output directories.
Acme and coastal-menu PDFs and previews remain byte-identical to their
baselines. This refresh records the reviewed table alignment change; it does
not claim that the complete bank statement matches browser layout.

The alpha 14 LTR alignment correction refreshes the first page of all three
examples. The inline-row layout previously applied physical text alignment only
while reordering bidirectional text. Applying it after that optional step also
honors the authored alignment of ordinary LTR text and inline objects:

- Acme's invoice number moves right by 60.998pt, affecting 2,415 pixels in
  `(818, 153, 1155, 169)`. Its two outlined `#` paths move with the text.
- The bank statement's phone number and website move right by 48.353pt and
  15.515pt. Seven contact-icon paths move right by 0.72pt within their
  right-aligned cells. The 3,322 changed pixels are confined to
  `(904, 88, 1150, 191)`; page two remains byte-identical.
- The coastal-menu title moves right by 36.734pt to center the inline table
  within its parent, affecting 23,170 pixels in `(1709, 262, 2278, 429)`.
  Other text and all vector paths remain unchanged.

Text, fonts, styles, vertical positions, page counts and dimensions are
unchanged. The before/after pages were visually inspected. A fresh Chromium
153 print reference confirms the authored right/center alignment; the bank
contact text's right edges are within 0.03pt of the browser cell edge, and both
menu title lines' centers are within 0.03pt of the browser container center.
Acme's residual text-bound right-edge difference is 0.456pt. This does not assert
complete browser parity or resolve other font/spacing differences. All seven
isolated local PDF/PNG outputs match the
[original failed CI artifact](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/39947906567/artifacts/12500480859)
byte for byte, and all three existing validation contracts pass. The original
failed comparison remains retained; no comparator or tolerance changed.

### Letter spacing on the Acme invoice

The invoice number uses `letter-spacing: 0.03em`. Fullbleed paints the
characters separately, so using a kerned width to right-align the run
placed the number beyond its container. On the 612 pt page with 46 CSS px
of right padding, the right edge is 577.5 pt. MuPDF reports a text bound of
577.956 pt before this change and 577.500 pt after it.

Only the number line moves. The 16 characters of `SAMPLE-2024-0042` move
left by 0.456 pt and the prefix and its two paths move left by 0.481 pt.
The 1,443 changed pixels in the reviewed 1224 × 1584 preview fall inside
`(939, 155, 1155, 170)`. Text, font choices, sizes and vertical positions
stay the same. The bank statement and coastal menu are byte-identical.
All seven local PDF and PNG outputs match the
[Windows CI artifact](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/50392202306/artifacts/17271076760).

### Coastal Menu SVG rule lengths

The two divider lines in [RightPanel](../examples/coastal_menu/components/right_panel.py)
use a 100 × 2 viewBox. The engine previously ignored their SVG width and
height attributes in inches. It drew each line 75 pt wide. The accent now
measures 68.4 pt (0.95 in) and the divider measures 322.56 pt (4.48 in).
The heights change from 1.5 pt each to 2.16 and 0.864 pt. The three paths
in the glass below move down by 0.024 pt.

The 2,297 changed pixels in the 2448 × 1224 preview are confined to
`(1707, 522, 2353, 664)`. The text and word positions are unchanged.
The Acme and bank documents match their previous hashes. All seven local
PDF and PNG outputs match the [Windows CI artifact](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/50627552325/artifacts/17367731846).

### Semibold text in the bank statement and menu

The statement period and three beverage names request weight 600. Both examples
load Inter with two variable axes. Fullbleed currently instantiates weights for
single-axis TrueType fonts, so these examples use the regular face with
synthesized weight.

| Page | Changed pixels | Bounds in the 144 dpi preview | PDF size before and after |
| --- | ---: | --- | ---: |
| Bank statement 1 | 1,608 | `(864, 414, 1148, 432)` | 19,385 to 38,652 bytes |
| Coastal menu 1 | 4,598 | `(1709, 762, 1950, 964)` | 15,819 to 48,521 bytes |

The Acme files and the second statement preview are byte-identical.
In a separate control, adding `font-synthesis-weight: none` to the six 600
declarations reproduced all three previous PDFs and all four previous PNGs
byte for byte. The examples keep the authored 600 rules.

The pypdf text runs kept their start positions to 0.001 pt. PDFium extracted the
same text. pypdf 6.19 added a line break before the statement date, with no change
to the words. Only `bytes_written` changed in the two validation reports. All
seven outputs match the [Windows build](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52303541271/artifacts/18054961593).

### Acme invoice date alignment

The date and calendar icon use `inline-flex` inside a right-aligned header.
The box now fits its contents. At 144 dpi, all 1,698 changed pixels fall
inside `(819, 190, 1154, 207)`. PDFium measured the date's rightmost digit at
576.840 pt and the invoice number's at 576.808 pt. The date's baseline stayed
at 689.25 pt.

Adding only `width: fit-content` to `.fb-date-line` on the parent build
reproduced the new PDF and preview byte for byte. PDFium and pypdf extracted
the same text before and after. Only `bytes_written` changed in the mount
validation report. The bank statement and coastal menu PDFs and previews
remained byte-identical.
