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

### Inline flex boxes and missing semibold faces in 2.5.66

The three example sources and input data are unchanged. Comparing the
installed 2.5.65 Windows wheel with the patch using the same data, PDFium
extracts the same text on all four pages. The only difference in each
example's validation JSON is `bytes_written`.

- The Acme date and contact rows use flex layout. The date moves down
  0.60pt. The email and site move 6pt right, and the item rows and totals
  move up 1.65pt. The 1224 × 1584 preview changes at 65,900 pixels.
- The statement period gains the requested weight on page one (1,608
  pixels). The second page preview is byte-identical.
- The menu drink names gain weight. Their baselines move down 0.725pt.
  The 2,448 × 1,224 preview changes at 4,598 pixels.

Reproduce with `python goldens/run_golden_suite.py --python python verify`.
The [layout tests](../tests/test_fullbleed_reported_layout.py) also check
the synthesis opt-out, button paint, wrapping and table column coordinates.

The 2.5.30 inline line-height correction moves only Acme's large heading up
0.75 points. Its 54px Inter, weight 800, `line-height: 1` baseline is now 72pt,
matching a Chrome 155 saved PDF using the same bundled font. At the golden's
144-DPI size, all changed pixels lie within `(69, 82, 542, 148)` on the
1224-by-1584 page. The remaining invoice content and the bank-statement and
coastal-menu baselines are unchanged. The installed inline-line-height gate
also retains independent controls for this font size and weight.


The 2.5.51 font-family cascade correction makes the coastal menu use its authored
Inter body font instead of Bootstrap's losing variable declaration. Its serif
headings, text content, and single-page layout remain intact. The old PDF had no
embedded fonts; the corrected PDF embeds Inter. Both 144-DPI previews were
reviewed, and the source-candidate output exactly matches the failed CI job's
reported PDF and PNG hashes. The Acme invoice and bank statement are unchanged.

The 2.5.54 review compared all four 144 dpi pages with the published 2.5.53
wheel. The changed areas are the invoice number and date, the contact and
amount columns of the statement, and two labels on the menu. The page counts
are unchanged. MuPDF, PDFium and Fullbleed returned identical text for each
pair. pypdf differed only in whitespace on the invoice. All three validation
reports changed only in `bytes_written`. The tests for shaped alignment
independently check the right edge using the embedded glyph advances.

### Inline advances on the 2.5 branch

I compared the installed 2.5.54 source build and the candidate with the same
document inputs. Matching the painter's word advances, rounding a text run
as a unit and using one horizontal hinting offset per run on each line
changes two first-page previews.

- In Acme, the calendar icon moves right by 0.152 pt, four invoice digits
  move right by 0.025 pt and `(8%)` after `Tax` moves left by 0.904 pt. The
  813 changed pixels are within `(748, 155, 1154, 1194)`.
- The bank statement's contact icons move left by 0.023 pt and its email
  address moves left by 0.041 pt. All 689 changed pixels are within
  `(906, 87, 1150, 187)`. Page two has the same preview bytes.

I inspected both sets of changes on the 1224 × 1584 previews. Page sizes,
text, fonts, text colors and vertical positions are unchanged. The coastal
menu PDF and preview are byte-identical. All three validation checks pass.
