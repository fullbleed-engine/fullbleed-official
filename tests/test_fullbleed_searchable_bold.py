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
        ("none", "Faux bold", "transform: rotate(4deg)"),
        ("none", "Faux bold", "font-style: italic"),
        ("none", "Café", ""),
        ("pdfua-1", "Café", ""),
        ("tagged", "Café", ""),
    ],
)
def test_transforms_unicode_and_profiles_retain_the_search_layer(profile, text, style):
    pdf = bytes(_engine(profile).render_pdf(f"<p>{text}</p>", CSS + f"p {{ {style} }}"))
    [page] = PdfReader(BytesIO(pdf)).pages
    assert page.extract_text().strip() == text
    assert b"/GlyphPaint" in page.get_contents().get_data()
    assert b"/Subtype /Type3" not in pdf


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
