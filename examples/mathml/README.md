<!-- SPDX-License-Identifier: MIT -->
# Print equations with MathML

[Open the one-page PDF](pendulum.pdf) · [Edit the Python source](pendulum.py)

[![Pendulum worksheet with a swing diagram, two equations with fractions and square roots, and a table of predicted times](pendulum.png)](pendulum.pdf)

Change `SHORT_CM` in `pendulum.py` to compare two pendulums. The second is
four times as long as the first. The script recalculates the table, draws
the pendulum with inline SVG and typesets each equation from MathML. The
lettering uses Noto Sans and Noto Sans Math from the Fullbleed wheel.

## Run the worksheet

Save [pendulum.py](https://github.com/fullbleed-engine/fullbleed-official/raw/refs/tags/v2.5.67/examples/mathml/pendulum.py)
in a new folder. With Python 3.10 or newer, run these commands there.
The first command asks pip to select the 2.5.67 wheel for your platform
from the GitHub release. The older 2.5.66 wheel on PyPI predates this feature.

```sh
python -m pip install --no-index --only-binary=:all: --find-links https://github.com/fullbleed-engine/fullbleed-official/releases/expanded_assets/v2.5.67 fullbleed==2.5.67
python pendulum.py
```

Open `pendulum.pdf` and `pendulum.png` in your working directory.
The script replaces those two files on each run.

## Add a fraction to HTML

Use `<math>` in a sentence or `<math display="block">` for a centered
equation. The numerator is the first child of `mfrac`. Use `mrow` to
keep a sum together inside the numerator or denominator.

```html
<p>Pour <math><mfrac><mn>3</mn><mn>4</mn></mfrac></math> cup of water.</p>
<math display="block">
  <mi>y</mi><mo>=</mo>
  <mfrac>
    <mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>
    <mn>2</mn>
  </mfrac>
</math>
```

The engine draws the bar as a vector and typesets the numbers as text.
It keeps the expression together across line and page breaks. Give long
equations their own block with enough space. Set the font, size and color
on the surrounding element. The formula uses one inherited text style.

## Already using KaTeX?

Generate MathML once in your application. For example, in a Node project
that already uses [KaTeX](https://katex.org/docs/options.html), pass the
resulting HTML to your Fullbleed renderer.

```js
import katex from "katex";

const fraction = katex.renderToString(String.raw`\frac{3}{4}`, {
  output: "mathml",
});
const html = `<p>Pour ${fraction} cup of water.</p>`;
```

The ordinary KaTeX pair of `katex-mathml` and `katex-html` branches also
works for supported expressions. Fullbleed uses the presentation branch
once and skips the TeX annotation. Raw TeX needs conversion before rendering.
The worksheet uses literal MathML and runs without KaTeX.

## Scope and text extraction

- The supported subset covers rows, identifiers, numbers, operators, text,
  spaces, stacked fractions with a bar, square roots, subscripts,
  superscripts and simple limits above or below an operator. Nested
  fractions and scripts are supported. The engine reads the first
  presentation child of `semantics`.
- Matrices, general roots, stretchy fences, accents, per-token styling
  and line breaking inside an equation are outside this example's scope.
  Unknown structures use ordinary HTML layout, which can flatten or
  duplicate a formula. Check the PDF when importing complex expressions.
- Fullbleed supplies linear PDF `ActualText` such as `3/4` or `(a+b)/2`.
  Set `alttext` on `math` to provide your own reading, as in the first
  equation. PDFium reads the replacement for a fraction. Some readers,
  including pypdf 6.19, extract the painted digits separately. Reading
  order in surrounding prose can vary by extractor. Test your target
  reader before relying on copy and paste.
