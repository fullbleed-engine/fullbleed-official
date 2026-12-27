"""Regenerate the original two-bar test font with fonttools 4.51.0.

The checked-in font and this script are MIT licensed. No external outlines.
A uses COLRv1, B uses legacy layers, C has an ordinary outline and X uses
an unsupported foreground brush in its second layer. D overlaps two blue
bars behind a single 50% opacity mask.
"""
from pathlib import Path

from fontTools.colorLib.builder import buildCOLR, buildCPAL
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables.otTables import CompositeMode, PaintFormat


def rectangle(x=None):
    pen = TTGlyphPen(None)
    if x is not None:
        pen.moveTo((x, 0))
        pen.lineTo((x, 700))
        pen.lineTo((x + 300, 700))
        pen.lineTo((x + 300, 0))
        pen.closePath()
    return pen.glyph()


def bar(index, alpha=1.0):
    return {
        "Format": PaintFormat.PaintGlyph,
        "Glyph": "left",
        "Paint": {
            "Format": PaintFormat.PaintSolid,
            "PaletteIndex": index,
            "Alpha": alpha,
        },
    }


def layers(second):
    return {
        "Format": PaintFormat.PaintColrLayers,
        "Layers": [
            bar(0),
            {"Format": PaintFormat.PaintTranslate, "dx": 500, "dy": 0, "Paint": second},
        ],
    }


def main():
    builder = FontBuilder(1000, isTTF=True)
    font = builder.font
    font.recalcTimestamp = False
    font["head"].created = font["head"].modified = 3800000000
    names = [".notdef", "space", "A", "B", "C", "D", "X", "left", "right"]
    builder.setupGlyphOrder(names)
    builder.setupCharacterMap({32: "space", **{ord(c): c for c in "ABCDX"}})
    boxes = {".notdef": 100, "left": 100, "right": 600, "C": 100}
    builder.setupGlyf({n: rectangle(boxes.get(n)) for n in names})
    builder.setupHorizontalMetrics({n: (1000, boxes.get(n, 0)) for n in names})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupNameTable({
        "familyName": "Fullbleed Bars",
        "styleName": "Regular",
        "fullName": "Fullbleed Bars Regular",
        "psName": "FullbleedBars-Regular",
    })
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    builder.setupPost()
    font["CPAL"] = buildCPAL([[(1, 0, 0, 1), (0, 0, 1, 1)]])
    font["COLR"] = buildCOLR({
        "A": layers(bar(1, 0.5)),
        "B": [("right", 0), ("left", 1)],
        "D": {
            "Format": PaintFormat.PaintComposite,
            "CompositeMode": CompositeMode.SRC_IN,
            "SourcePaint": {
                "Format": PaintFormat.PaintColrLayers,
                "Layers": [
                    bar(1),
                    {"Format": PaintFormat.PaintTranslate, "dx": 200, "dy": 0, "Paint": bar(1)},
                ],
            },
            "BackdropPaint": {"Format": PaintFormat.PaintSolid, "PaletteIndex": 0, "Alpha": 0.5},
        },
        "X": layers(bar(0xFFFF)),
    }, glyphMap=font.getReverseGlyphMap(), clipBoxes={"A": (0, 0, 1000, 700)})
    builder.save(Path(__file__).with_name("FullbleedBars-Regular.ttf"))


if __name__ == "__main__":
    main()
