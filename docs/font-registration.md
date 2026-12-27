# Registering font families and weights

Register the font files your document uses with `PdfEngine(font_files=[...])`,
`font_dirs=[...]`, or an `AssetBundle`. Fullbleed reads these assets directly;
it does not search system fonts.

When regular and italic faces share a family name, normal text selects the
regular face even if the italic file was registered first. The default family
face prefers upright fonts, then the CSS weight-400 fallback order: 400 through
500, lighter weights descending, and heavier weights ascending. Both legacy
and typographic family names are recognized.

For example, after registering `DMSerifDisplay-Regular.ttf` and
`DMSerifDisplay-Italic.ttf` from this repository's
[`design_showcase/fonts`](../examples/design_showcase/fonts):

```css
body { font-family: "DM Serif Display"; font-style: normal; }
em { font-style: italic; }
```

Use explicit `@font-face` mappings when a document needs to choose exact source
faces, including fonts whose variant names differ from the family name:

```css
@font-face {
  font-family: "Brand";
  src: local("DMSerifDisplay-Regular");
  font-style: normal;
  font-weight: 400;
}
@font-face {
  font-family: "Brand";
  src: local("DMSerifDisplay-Italic");
  font-style: italic;
  font-weight: 400;
}
body { font-family: "Brand"; }
```

Here, `local()` refers to a font already registered with the engine. PostScript
names, full face names, and supplied source aliases remain available for exact
selection. Duplicate explicit aliases and equally ranked family faces retain
the first registration. Directory entries are processed in sorted path order;
use an explicit file list when duplicate fonts need a particular priority.

Starting with 2.5.8, documents that accidentally used an italic or bold family
default can change appearance and line breaks when the regular face is also
registered. Review existing PDF baselines when upgrading. To intentionally use
italics, set `font-style: italic` or map the exact face with `@font-face`.

The installed-wheel [family smoke check](../tools/smoke_font_families.py)
compares embedded face names, extracted text, and native/PDFium previews against
explicit-face controls for file, directory, bundle, fixed-template, and reflow
rendering. This is a focused regression check, not a claim of complete CSS font
matching conformance.

## Numeric weights and variable fonts

Fullbleed 2.5.52 and later select registered static faces by numeric
`font-weight`, including 500 and 600. When an exact weight is unavailable,
the engine uses CSS fallback ordering. On 2.5.51 use explicit `@font-face`
mappings to the registered PostScript names for each weight.

Register every static face you need. For example, with Pretendard Regular,
Medium, SemiBold, and Bold registered, 2.5.52 and later select those faces for
`font-family: Pretendard` with weights 400, 500, 600, and 700 respectively.
An explicit PostScript name selects that particular face instead of the family.

### Single-axis TrueType weights in 2.5.53

The fix for [#159](https://github.com/fullbleed-engine/fullbleed-official/issues/159)
lets you register `NotoSansKR[wght].ttf` once and select a weight by family.
The first use of each weight creates a static face. Reuse the engine to share
those faces across documents.

```python
import fullbleed

engine = fullbleed.PdfEngine(font_files=["NotoSansKR[wght].ttf"])
html = "".join(f'<p style="font-weight:{w}">한글 {w}</p>' for w in (400, 500, 600, 700))
pdf = engine.render_pdf(html, 'body { font-family: "Noto Sans KR"; }')
```

This path covers 100 through 900 in steps of 100 within the font's range.
It requires a single `wght` axis and simple TrueType outlines with `gvar` data.
An exact static face of the requested style takes priority. Explicit face
names still select that face. Fonts with composite glyphs, multiple axes or
CFF2 outlines and requests outside those steps keep the previous face-selection
behavior. Check the embedded faces when using a new font.

### Preparing static files

For earlier releases or a font outside the supported range, use the publisher's static
files or prepare the instances with FontTools. Only this preparation step
requires FontTools.

```python
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

with TTFont("NotoSansKR[wght].ttf") as variable:
    for weight in (400, 500, 600, 700):
        instance = instantiateVariableFont(
            variable, {"wght": weight},
            inplace=False, static=True, updateFontNames=True,
        )
        instance.save(f"NotoSansKR-{weight}.ttf")
        print(weight, instance["name"].getDebugName(6))
```

The printed PostScript names identify the generated faces for explicit
`@font-face` mappings. Do not assume a file's name is also its internal font
name. Use `font-synthesis: none` when checking that the chosen static outlines,
rather than a synthesized style, provide the requested weight.

## Fonts in page headers and footers

Starting with 2.5.48, page-margin text uses registered `@font-face` aliases too:

```css
@page {
  @bottom-center {
    content: "Page " counter(page) " of " counter(pages);
    font-family: "Brand", "Noto Sans";
    font-size: 10pt;
  }
}
```

The `Brand` mapping above selects the supplied display face. Register any
fallback fonts you want to use as well. A page inherits its typography from
`html`; `@page` overrides that root style, and each margin box can override
the page. A family set only on `body` does not set the page's family.
An inherited alias is matched again when a page or margin box changes
`font-weight`, so its corresponding registered source can be selected.

The [margin-font check](../tools/smoke_page_margin_fonts.py) compares aliases
with explicit-face controls in ordinary, fixed-template and reflow PDFs,
including fallback lists, named pages and font-face `size-adjust`.

## Controlling synthetic styles

When the selected registered face lacks a requested bold or slanted style,
`font-synthesis` controls which approximations Fullbleed may draw:

```css
/* Permit artificial italics, but keep the regular face's weight. */
.label { font-weight: 700; font-style: italic; font-synthesis: style; }

/* Keep bold synthesis while disabling artificial italics. */
.total { font-weight: 700; font-style: italic; font-synthesis: weight; }

/* Disable all synthetic variants, or override just one control. */
.exact { font-synthesis: none; }
.upright { font-synthesis-style: none; }
```

The shorthand independently sets `weight`, `style`, `small-caps`, and `position`;
omitted controls become `none`. The longhands `font-synthesis-weight`,
`font-synthesis-style`, `font-synthesis-small-caps`, and `font-synthesis-position`
accept `auto` or `none`. The style longhand also accepts `oblique-only`, which
permits a synthetic `font-style: oblique` but does not synthesize an italic
request. These properties inherit. `initial` restores all synthesis controls;
`auto` is a longhand value, not a valid shorthand value.

The controls do not suppress a real bold or italic face already selected by
font matching. SVG text inherits the document's weight/style controls and
supports overrides in its own inline and embedded CSS. Small-cap controls govern
HTML's existing synthetic small caps; position controls govern the default
footnote-call superscript fallback. They do not add general OpenType small-cap
or positional-substitution support. Synthetic small caps with fixed binding
slots remain unsupported; use compiled reflow for those templates.
The finalized-PDF preview reader can also omit the synthetic-bold stroke on
fixed binding slots; inspect the emitted PDF in an independent viewer when
using that combination.

The [synthesis smoke check](../tools/smoke_font_synthesis.py) registers a known
regular font and compares each combination with explicit style controls in
ordinary, fixed, and reflow output. It retains PDFs, extracted text, and native,
finalized, and PDFium previews; small-cap positive controls cover ordinary and
reflow output. CI runs this check on Windows and Linux. The comparisons verify
the named controls, not complete CSS Fonts conformance.

## Color symbols

Use a local TrueType font with COLR and CPAL tables. The [A5 packing list](https://github.com/fullbleed-engine/fullbleed-official/tree/master/examples/color_glyphs/) includes a full Python example, its output, and a link to the exact Noto font. Try a small sample first.

```python
from pathlib import Path

from fullbleed import PdfEngine

engine = PdfEngine(font_files=["Noto-COLRv1.ttf"])
pdf = engine.render_pdf(
    '<p><span class="symbol">✅</span> Checked by Lane</p>',
    '.symbol { font: 24pt "Noto Color Emoji" }',
)
Path("checked.pdf").write_bytes(pdf)
```

This path handles ordinary filled Unicode text in the default PDF profile. For a glyph with an empty monochrome outline, Fullbleed can draw static COLR v0 layers and a subset of COLR v1. Supported paints include solid palette colors, opacity, translation, scaling, affine transforms and a single source-in mask with a solid backdrop. Repeated symbols share a vector form.

- Use the default palette. Gradient paints, variable paints, foreground brushes, nested masks and clips that cut into a path are outside this subset. Bitmap and SVG-only fonts use different formats.
- If any layer is unsupported, the writer skips that glyph's color drawing and keeps the font program. A reader may show a blank if there is no monochrome outline. One unsupported symbol can increase the size of the whole PDF.
- Check the final PDF when using named PDF profiles, synthetic font styles or compiled text replacements. These paths do not all draw color layers. A preview of the source HTML can differ from the final PDF.
- Keep important information in words. Readers vary in their handling of text associated with empty glyph outlines, even when the vector symbol is visible.
