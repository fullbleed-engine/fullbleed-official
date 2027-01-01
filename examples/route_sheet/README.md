# Print a delivery slip for each stop

[Open the three slips](north-loop.pdf) · [Edit the HTML and CSS](north-loop.html)

Each 6 × 4 inch page carries one stop, a pickup list and a handling note.
All three pages use the bundled Inter font. The example needs Fullbleed
2.5.70 or newer for floated time labels and italic emphasis.

## Try it

Save [north-loop.html](north-loop.html) in an empty folder. With Python 3.10 or newer,
run these commands there.

```sh
python -m pip install --no-index --only-binary=:all: --find-links https://github.com/fullbleed-engine/fullbleed-official/releases/expanded_assets/v2.5.70 fullbleed==2.5.70
fullbleed render --html north-loop.html --asset @inter --out north-loop.pdf --fail-on overflow --fail-on missing-glyphs
```

Change `09:30` to `10:15` and run the second command again. Only Hill
Market on page two should change.

## How the layout works

- Put the time before the heading. Float it right to leave room for the
  stop name. Each note uses `<em>` for emphasis. To keep notes upright,
  add `.note em { font-style: normal }`.
- A 52pt top margin leaves room for the fixed band. Its top edge sits
  38pt above the content area, or 14pt from the paper edge.
- The rule `section + section { break-before: page }` starts each new
  stop on a fresh page. The footer counts pages, so check that each
  list still fits on a single slip after adding items.
