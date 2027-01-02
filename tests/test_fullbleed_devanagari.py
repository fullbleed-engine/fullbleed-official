"""Read the actual PDF so a correct preview cannot hide a broken text layer."""
from importlib.resources import files
from io import BytesIO

from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest

import fullbleed


CSS = """
    @page { size: 390pt 120pt; margin: 0 }
    * { margin: 0; padding: 0 }
    body { font: 20pt/32pt Example }
"""
WORDS = ["कवि", "स्थिति", "कार्यालय", "कृषि", "निर्णय", "प्रदर्शनी", "कवि।कवि"]


def _engine():
    font = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle = fullbleed.AssetBundle()
    bundle.add_file(str(font), fullbleed.AssetKind.Font, name="Example")
    engine = fullbleed.PdfEngine(document_lang="hi-IN")
    engine.register_bundle(bundle)
    return engine


def _extract(data):
    doc = pdfium.PdfDocument(data)
    try:
        return [page.get_textpage().get_text_bounded().strip() for page in doc]
    finally:
        doc.close()


def _painted_x(page):
    """Follow the serialized text origins and widths, in points."""
    font = page["/Resources"]["/Font"]["/F1"]["/DescendantFonts"][0].get_object()
    entries = font["/W"]
    widths = {int(entries[i]): float(entries[i + 1][0]) for i in range(0, len(entries), 2)}
    origin = pen = spacing = 0
    for args, op in page.get_contents().operations:
        if op == b"Tf":
            size = float(args[1])
        elif op == b"Td":
            origin += float(args[0])
            pen = origin
        elif op == b"Tc":
            spacing = float(args[0])
        elif op == b"Tj":
            data = args[0]
            gid = int.from_bytes(data if isinstance(data, bytes) else data.original_bytes, "big")
            yield gid, pen, widths[gid]
            pen += size * widths[gid] / 1000 + spacing
        elif op == b"ET":
            assert spacing == 0, "character spacing must not leak into the next run"


@pytest.mark.parametrize("size", [12.5, 20])
def test_marks_return_to_the_shaped_origin(size):
    css = CSS + f"body {{ font-size: {size}pt }}"
    pdf = bytes(_engine().render_pdf("<p>कृषि</p>", css))
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    assert page.extract_text().strip() == "कृषि"
    marks = list(_painted_x(page))
    # Independent HarfBuzz origins for the bundled font, listed in input
    # order. The second glyph is a zero-width mark with x_offset = -221.
    assert [gid for gid, _, _ in marks] == [3942, 3978, 3988, 4031]
    assert marks[1][2] == 0
    assert [x for _, x, _ in marks] == pytest.approx(
        [x * size / 1000 for x in [0, 768 - 221, 768 + 259, 768]], abs=0.001
    )


def test_english_label_does_not_disable_indic_shaping():
    pdf = bytes(_engine().render_pdf("<p>Hindi कवि</p>", CSS))
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    assert page.extract_text().strip() == "Hindi कवि"
    assert _extract(pdf) == ["Hindi कवि"]
    glyphs = list(_painted_x(page))[-3:]
    assert [gid for gid, _, _ in glyphs] == [3942, 4004, 4030]
    assert glyphs[2][1] < glyphs[1][1]  # short i appears to the left of va


@pytest.mark.parametrize("mode", ["fixed", "reflow", "compact"])
def test_compiled_text_retains_logical_order(mode):
    template = _engine().compile_pdf("<p>{{word}}</p>", CSS)
    bindings = {"word": WORDS}
    if mode == "fixed":
        pdf = template.render_pdf_bindings(bindings)
    else:
        pdf = template.render_pdf_reflow_bindings(
            bindings, compression="compact" if mode == "compact" else "throughput"
        )
    data = bytes(pdf)
    assert _extract(data) == WORDS
    pages = PdfReader(BytesIO(data), strict=True).pages
    assert [page.extract_text().strip() for page in pages] == WORDS


@pytest.mark.parametrize("word", ["नई दिल्ली", "क्\u200cषि", "क्\u200dषि"])
def test_actual_text_preserves_decomposition_and_joiners(word):
    # A shared glyph ID cannot encode every source using ToUnicode alone.
    pdf = bytes(_engine().render_pdf(f"<p>{word}</p>", CSS))
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    spans = [args[1]["/ActualText"] for args, op in page.get_contents().operations
             if op == b"BDC" and "/ActualText" in args[1]]
    assert spans == [word]
    assert _extract(pdf) == [word]


@pytest.mark.parametrize("order", [["मुंबई", "कार्यालय"], ["कार्यालय", "मुंबई"]])
@pytest.mark.parametrize("mode", ["direct", "fixed", "reflow"])
def test_decomposed_vowel_cannot_replace_reph_in_other_records(order, mode):
    # In this font one of the parts of ई has the same ID as the reph in
    # कार्यालय. ToUnicode should use the direct mapping in either page order.
    engine = _engine()
    if mode == "direct":
        pdf = engine.render_pdf("".join(f"<p>{text}</p>" for text in order),
                                CSS + "p + p { break-before: page }")
    else:
        template = engine.compile_pdf("<p>{{word}}</p>", CSS)
        render = template.render_pdf_bindings if mode == "fixed" else template.render_pdf_reflow_bindings
        pdf = render({"word": order})
    data = bytes(pdf)
    assert _extract(data) == order
    pages = PdfReader(BytesIO(data), strict=True).pages
    assert [page.extract_text().strip() for page in pages] == order


# A vowel can share the mark used as a reph. A ligature can also absorb
# the reph before the first surviving glyph of a syllable. Mix both cases
# with words that reuse the same shapes for different text.
SPELLINGS = [
    "नई दिल्ली", "मुंबई", "कार्यालय", "इ", "हुईं",
    "केंद्र", "कवियों", "किताबें", "किताबों", "ओं", "आरक्षण",
    "छात्रों के लिए निर्देश", "देश", "विद्यार्थी", "थी", "प्रशिक्षणार्थी",
    "कक्षा में विद्यार्थियों के लिए निर्देश", "क्\u200dषि", "क्\u200cषि",
]


@pytest.mark.parametrize("mode", ["direct", "fixed", "reflow", "compact"])
def test_hindi_spelling_is_independent_of_record_order(mode):
    engine = _engine()
    template = engine.compile_pdf("<p>{{word}}</p>", CSS)
    for order in (SPELLINGS, SPELLINGS[::-1], SPELLINGS):
        if mode == "direct":
            html = "".join(f"<p>{word}</p>" for word in order)
            pdf = engine.render_pdf(html, CSS + "p + p { break-before: page }")
        elif mode == "fixed":
            pdf = template.render_pdf_bindings({"word": order})
        else:
            pdf = template.render_pdf_reflow_bindings(
                {"word": order}, compression="compact" if mode == "compact" else "throughput"
            )
        data = bytes(pdf)
        assert _extract(data) == order
        pages = PdfReader(BytesIO(data), strict=True).pages
        assert [p.extract_text().strip() for p in pages] == order


def test_spelling_aliases_share_glyphs_and_preserve_advances():
    # The two vowel signs share a glyph in this font. Compare the actual
    # glyph IDs and widths against each word printed independently.
    engine = _engine()
    words = ["खेलें", "खेलों", "खेलें", "खेलों"]
    data = bytes(engine.render_pdf("".join(f"<p>{w}</p>" for w in words),
                                  CSS + "p + p { break-before: page }"))
    pages = PdfReader(BytesIO(data), strict=True).pages
    font = pages[0]["/Resources"]["/Font"]["/F1"]["/DescendantFonts"][0].get_object()
    mapping = font["/CIDToGIDMap"].get_data()
    assert len(mapping) % 2 == 0
    for word, page in zip(words, pages):
        [ref] = PdfReader(BytesIO(bytes(engine.render_pdf(f"<p>{word}</p>", CSS))), strict=True).pages
        assert page.extract_text().strip() == word
        assert ref.extract_text().strip() == word
        ref_font = ref["/Resources"]["/Font"]["/F1"]["/DescendantFonts"][0].get_object()
        assert ref_font["/CIDToGIDMap"] == "/Identity"
        positions = [
            (int.from_bytes(mapping[2 * cid:2 * cid + 2], "big"), origin, width)
            for cid, origin, width in _painted_x(page)
        ]
        assert positions == list(_painted_x(ref))
    assert list(_painted_x(pages[0])) == list(_painted_x(pages[2]))
    assert list(_painted_x(pages[1])) == list(_painted_x(pages[3]))
