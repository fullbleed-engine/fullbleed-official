"""Check searchable synthetic bold in generated PDFs and saved-file previews."""
from contextlib import closing
from importlib import resources
from io import BytesIO

import fullbleed
from PIL import Image
from pypdf import PdfReader
import pypdfium2 as pdfium
import pytest


CSS = """
    @page { size: 432px 172px; margin: 0 }
    * { margin: 0 }
    body { padding: 16px; font: 36px/1.5 Sample }
    p { font-weight: bold }
"""


def _engine(profile="none"):
    engine = fullbleed.PdfEngine(
        pdf_profile=profile, document_title="Proof", document_lang="en-US"
    )
    assets = fullbleed.AssetBundle()
    font = resources.files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    assets.add_file(str(font), fullbleed.AssetKind.Font, name="Sample")
    engine.register_bundle(assets)
    return engine


def _ink(image):
    return sum((255 - i) * n for i, n in enumerate(image.convert("L").histogram()))


@pytest.mark.parametrize("text", ["Faux bold", "VAWA VA To", "A1.00 $9.99 #03", "Glow"])
def test_bold_only_page_paints_and_extracts_one_text_run(tmp_path, text):
    engine = _engine()
    html = f"<p>{text}</p>"
    css = CSS + ("p { font-size: 50px }" if text == "Glow" else "")
    pdf = bytes(engine.render_pdf(html, css))
    assert pdf == bytes(engine.compile_pdf(html, css).render_pdf())
    [page] = PdfReader(BytesIO(pdf)).pages
    assert page.extract_text().strip() == text
    fonts = page["/Resources"]["/Font"]
    [bold] = [f.get_object() for f in fonts.values() if f.get_object()["/Subtype"] == "/Type3"]
    assert "/ToUnicode" in bold
    assert len(bold["/CharProcs"]) == len(set(text)) + 1  # includes .notdef
    # Spaces are advance-only glyphs. Their widths and codes must survive
    # selection, including the space immediately after a kerned pair.
    if " " in text:
        assert bold["/Widths"][32 - bold["/FirstChar"]] > 0
        assert b"<20> <0020>" in bold["/ToUnicode"].get_data()
    stream = page.get_contents().get_data()
    assert b"/GlyphPaint" not in stream
    assert stream.count(b" TJ") == 1 and b" Tj" not in stream
    if text == "VAWA VA To":
        assert stream.count(b"> ") >= 1  # positioning adjustment inside TJ

    with pdfium.PdfDocument(pdf) as doc:
        with closing(doc[0]) as rendered:
            with closing(rendered.get_textpage()) as tp:
                assert tp.get_text_bounded().strip() == text
            with closing(rendered.render(scale=2)) as bitmap:
                reference_ink = _ink(bitmap.to_pil())
    path = tmp_path / "bold.pdf"
    path.write_bytes(pdf)
    # A fresh engine must be able to recover the source outlines from the
    # saved PDF without the originating engine or a regular-weight text run.
    [png] = fullbleed.PdfEngine().render_finalized_pdf_image_pages(str(path), 144)
    native_ink = _ink(Image.open(BytesIO(bytes(png))))
    assert reference_ink > 0
    assert native_ink == pytest.approx(reference_ink, rel=0.10)


@pytest.mark.parametrize(
    "profile, text, style",
    [
        ("none", "Café", "transform: rotate(4deg)"),
        ("none", "Café", "font-style: italic"),
        ("none", "Café", ""),
        ("pdfua-1", "Café", ""),
        ("tagged", "Café", ""),
    ],
)
def test_unicode_with_transforms_and_profiles_retains_the_search_layer(profile, text, style):
    pdf = bytes(_engine(profile).render_pdf(f"<p>{text}</p>", CSS + f"p {{ {style} }}"))
    [page] = PdfReader(BytesIO(pdf)).pages
    assert page.extract_text().strip() == text
    assert b"/GlyphPaint" in page.get_contents().get_data()
    assert b"/Subtype /Type3" not in pdf


@pytest.mark.parametrize("text", ["Bees fly", "Café"])
def test_bold_outlines_compress_without_losing_searchable_text(text):
    pdf = bytes(_engine().render_pdf(f"<p>{text}</p>", CSS))
    [page] = PdfReader(BytesIO(pdf)).pages
    assert page.extract_text().strip() == text
    resources = page["/Resources"]
    if text.isascii():
        [font] = [f.get_object() for f in resources["/Font"].values()
                  if f.get_object()["/Subtype"] == "/Type3"]
        glyphs = [ref.get_object() for ref in font["/CharProcs"].values()]
        assert any(glyph.get_data() == b"0 0 d0\n" and "/Filter" not in glyph for glyph in glyphs)
    else:
        glyphs = [ref.get_object() for name, ref in resources["/XObject"].items()
                  if name.startswith("/GlyphPaint")]

    # Let an independent PDF reader decode the actual procedures. Spaces
    # and other tiny programs stay below the content compression threshold.
    programs = [(glyph, glyph.get_data()) for glyph in glyphs]
    large = [glyph for glyph, data in programs if len(data) >= 128]
    assert large and all(glyph.get("/Filter") == "/FlateDecode" for glyph in large)
    assert all("/Filter" not in glyph for glyph, data in programs if len(data) < 128)


def test_tagging_keeps_the_same_visible_text_and_searchable_heading(tmp_path):
    images = []
    for profile in ("none", "tagged", "pdfua1", "pdfua2"):
        pdf = bytes(_engine(profile).render_pdf("<p>Faux bold 72</p>", CSS))
        [page] = PdfReader(BytesIO(pdf)).pages
        assert page.extract_text().strip() == "Faux bold 72"
        stream = page.get_contents().get_data()
        assert stream.count(b" TJ") == 1 and b"/T3F" in stream
        if profile != "none":
            assert "/StructTreeRoot" in page.pdf.trailer["/Root"]
            assert b"/MCID" in stream
        path = tmp_path / f"{profile}.pdf"
        path.write_bytes(pdf)
        report = fullbleed.extract_pdf_page_texts(str(path))
        assert report["ok"] and report["pages"][0]["text"].strip() == "Faux bold 72"
        with pdfium.PdfDocument(pdf) as doc, closing(doc[0]) as rendered:
            with closing(rendered.render(scale=2)) as bitmap:
                images.append(bitmap.to_pil().convert("RGB").tobytes())
    assert len(set(images)) == 1


def test_two_characters_can_share_one_bold_outline(tmp_path):
    from fontTools.ttLib import TTFont

    # Emulate an all-caps font that maps both cases to the same glyph.
    font = resources.files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    caps = tmp_path / "caps.ttf"
    with TTFont(str(font), recalcTimestamp=False) as face:
        for table in face["cmap"].tables:
            if table.isUnicode() and ord("A") in table.cmap:
                table.cmap[ord("a")] = table.cmap[ord("A")]
        face.save(caps)

    engine = fullbleed.PdfEngine(font_files=[str(caps)])
    pdf = bytes(engine.render_pdf("<h1>Aa</h1>", "body { font-family: 'Noto Sans' }"))
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    assert page.extract_text().strip() == "Aa"
    fonts = page["/Resources"]["/Font"]
    [bold] = [f.get_object() for f in fonts.values() if f.get_object()["/Subtype"] == "/Type3"]
    assert len(bold["/CharProcs"]) == 2  # .notdef and the shared glyph
    a, upper, b, lower = bold["/Encoding"]["/Differences"]
    assert (a, b) == (ord("A"), ord("a")) and upper == lower
    path = tmp_path / "caps.pdf"
    path.write_bytes(pdf)
    report = fullbleed.extract_pdf_page_texts(str(path))
    assert report["ok"] and report["pages"][0]["text"].strip() == "Aa"


@pytest.mark.parametrize("transform", [
    "rotate(7deg)", "scale(.90, 1.12)", "skewX(-10deg)",
    "translate(3px, 2px) rotate(-4deg)",
])
@pytest.mark.parametrize("style", ["normal", "italic", "oblique -14deg"])
def test_transformed_ligatures_copy_and_replay(tmp_path, style, transform):
    engine = _engine()
    text = "Ag office"
    html = f"<p>{text}</p>"
    css = CSS + f"""
        p {{ width: 288px; text-align: center; font-style: {style};
             transform: {transform}; transform-origin: 20% 70% }}
    """
    pdf = bytes(engine.render_pdf(html, css))
    assert pdf == bytes(engine.compile_pdf(html, css).render_pdf())
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    assert page.extract_text().strip() == text
    stream = page.get_contents().get_data()
    assert stream.count(b" TJ") == 1 and b"/GlyphPaint" not in stream
    fonts = page["/Resources"]["/Font"]
    [bold] = [f.get_object() for f in fonts.values() if f.get_object()["/Subtype"] == "/Type3"]
    assert b"<006600660069>" in bold["/ToUnicode"].get_data()
    path = tmp_path / "transformed.pdf"
    path.write_bytes(pdf)
    report = fullbleed.extract_pdf_page_texts(str(path))
    assert report["ok"] and report["pages"][0]["text"].strip() == text

    with pdfium.PdfDocument(pdf) as doc, closing(doc[0]) as rendered:
        with closing(rendered.get_textpage()) as tp:
            assert tp.get_text_bounded().strip() == text
        with closing(rendered.render(scale=3)) as bitmap:
            reference = bitmap.to_pil().convert("L")
    [png] = fullbleed.PdfEngine().render_finalized_pdf_image_pages(str(path), 216)
    native = Image.open(BytesIO(bytes(png))).convert("L")
    # Check both location and shape. Counting pixels alone would miss a
    # translated run or a missing shear on a symmetric line.
    from PIL import ImageChops

    masks = [image.point(lambda v: 255 if v < 128 else 0) for image in (reference, native)]
    assert masks[0].getbbox() is not None
    assert masks[1].getbbox() == pytest.approx(masks[0].getbbox(), abs=2)
    overlap = ImageChops.darker(*masks).histogram()[255]
    union = ImageChops.lighter(*masks).histogram()[255]
    assert overlap / union > 0.80


@pytest.mark.parametrize("profile", ["none", "tagged", "pdfua1", "pdfua2"])
def test_shared_bold_face_preserves_distinct_ligatures(profile):
    html = "<p>office</p><p>fluff</p>"
    css = CSS + "p:first-child { font-style: italic }"
    pdf = bytes(_engine(profile).render_pdf(html, css))
    [page] = PdfReader(BytesIO(pdf), strict=True).pages
    assert page.extract_text().split() == ["office", "fluff"]
    stream = page.get_contents().get_data()
    assert b"/GlyphPaint" not in stream
    assert stream.count(b" TJ") == 2
    fonts = page["/Resources"]["/Font"]
    [bold] = [f.get_object() for f in fonts.values() if f.get_object()["/Subtype"] == "/Type3"]
    cmap = bold["/ToUnicode"].get_data()
    for letters in (b"006600660069", b"0066006C", b"00660066"):
        assert cmap.count(b"<" + letters + b">") == 1


@pytest.mark.parametrize("profile", ["none", "tagged", "pdfua1", "pdfua2"])
@pytest.mark.parametrize("effect", ["span", "p", "div, p", "clip", "isolation"])
def test_compositing_preserves_bold_ligature_selection(profile, effect, tmp_path):
    engine = _engine(profile)
    html = "<div><p><span><span>office</span></span></p></div>"
    css = CSS + "p { font-style: italic }"
    placements = []
    inks = []
    effects = {
        "clip": ["", "p { clip-path: inset(0) }"],
        "isolation": ["", "p { isolation: isolate }"],
    }
    rules = effects.get(effect, [f"{effect} {{ opacity: {alpha} }}" for alpha in (1, 0.5, 0)])
    for index, rule in enumerate(rules):
        pdf = bytes(engine.render_pdf(html, css + rule))
        [page] = PdfReader(BytesIO(pdf), strict=True).pages
        assert page.extract_text().strip() == "office"
        path = tmp_path / f"{profile}-{index}.pdf"
        path.write_bytes(pdf)
        report = fullbleed.extract_pdf_page_texts(str(path))
        assert report["ok"] and report["pages"][0]["text"].strip() == "office"
        with pdfium.PdfDocument(pdf) as doc, closing(doc[0]) as rendered:
            with closing(rendered.get_textpage()) as tp:
                assert tp.get_text_bounded().strip() == "office"
                placements.append([tuple(tp.get_charbox(i)) for i in range(tp.count_chars())])
            with closing(rendered.render(scale=2)) as bitmap:
                inks.append(_ink(bitmap.to_pil()))
    # PDFium composes another floating-point transform for each nested form.
    for actual in placements[1:]:
        assert len(actual) == len(placements[0])
        for box, control in zip(actual, placements[0]):
            assert box == pytest.approx(control, abs=0.001)
    if effect in effects:
        assert inks[0] == pytest.approx(inks[1], rel=0.01)
    else:
        assert inks[0] > inks[1] > inks[2] == 0


@pytest.mark.parametrize("effect", ["", "opacity: .5", "opacity: .5; overflow: hidden"])
@pytest.mark.parametrize("text", ["OO", "OOO", "WW", "OOA"])
def test_tight_repeated_bold_letters_remain_distinct(tmp_path, text, effect):
    # Separate text objects can make a reader discard a tightly spaced
    # second copy of the same letter as a duplicate at the same position.
    engine = _engine()
    pdf = engine.render_pdf(
        f"<p>{text}</p>",
        CSS + f"p {{ font-size: 80px; letter-spacing: -0.44em; {effect} }}",
    )
    path = tmp_path / "tight.pdf"
    path.write_bytes(pdf)
    [page] = fullbleed.extract_pdf_page_texts(str(path))["pages"]
    assert "".join(page["text"].split()) == text
    assert PdfReader(path).pages[0].extract_text().strip() == text
    with closing(pdfium.PdfDocument(pdf)) as doc:
        with closing(doc[0]) as rendered:
            with closing(rendered.get_textpage()) as tp:
                assert tp.get_text_bounded().strip() == text
