"""PDF outlines in the public renderer, inspected with an independent reader."""

import io
from pathlib import Path

import fullbleed
import fullbleed_assets
from pypdf import PdfReader
import pytest


CSS = """@page { size: 360pt 420pt; margin: 18pt }
body { margin: 0; font: 12pt 'Noto Sans' }
h1, h2, h3, h4, h5, h6 { font: 18pt/24pt 'Noto Sans'; margin: 0 0 10pt }
.new { break-before: page }"""
ENABLE = 'data-fb-bookmarks="headings"'


def engine(profile="none"):
    return fullbleed.PdfEngine(
        pdf_profile=profile, document_lang="en-US", document_title="Shipping handbook",
        font_files=[str(fullbleed_assets.asset_path("fonts/NotoSans-Regular.ttf"))],
    )


def read(data):
    return PdfReader(io.BytesIO(bytes(data)), strict=True)


def outline(pdf, entries=None, depth=1):
    result = []
    for item in pdf.outline if entries is None else entries:
        if isinstance(item, list):
            result.extend(outline(pdf, item, depth + 1))
        else:
            assert item.typ == "/XYZ"
            assert 0 <= float(item.left) < 360
            assert 0 < float(item.top) <= 420
            result.append((depth, item.title, pdf.get_destination_page_number(item)))
    return result


@pytest.mark.parametrize("profile", ["none", "tagged"])
def test_heading_tree_and_links(profile):
    source = f"""<body {ENABLE}>
    <h1>Dispatch <em>guide</em></h1>
    <a href="#pack">Packing</a>
    <h3 id="pack">Boxes &amp; tape</h3>
    <h6 data-fb-bookmark="Montréal: (A) &amp; B">Routing list</h6>
    <h2 class="new">Dispatch guide</h2>
    <h1>Returns</h1></body>"""
    renderer = engine(profile)
    data = renderer.render_pdf(source, CSS)
    assert data == renderer.render_pdf(source, CSS)
    pdf = read(data)
    assert outline(pdf) == [
        (1, "Dispatch guide", 0), (2, "Boxes & tape", 0),
        (3, "Montréal: (A) & B", 0), (2, "Dispatch guide", 1),
        (1, "Returns", 1),
    ]
    root = pdf.root_object["/Outlines"]
    assert root["/Count"] == 5
    first, last = root["/First"], root["/Last"]
    assert first["/Count"] == 3
    assert first["/First"]["/Count"] == 1
    assert first["/Next"].indirect_reference == last.indirect_reference
    assert last["/Prev"].indirect_reference == first.indirect_reference
    assert first["/Parent"].indirect_reference == root.indirect_reference
    assert first["/Last"]["/Parent"].indirect_reference == first.indirect_reference
    assert "/Count" not in last and "/Next" not in last
    assert first["/Dest"][3] > first["/First"]["/Dest"][3]
    assert len(pdf.pages[0]["/Annots"]) == 1
    assert pdf.pages[0]["/Annots"][0].get_object()["/Dest"][0] == pdf.pages[0].indirect_reference
    assert "/Annots" not in pdf.pages[1]
    plain = read(renderer.render_pdf(source.replace(ENABLE, "").replace(
        'data-fb-bookmark="Montréal: (A) &amp; B"', ""
    ), CSS))
    assert "/Outlines" not in plain.root_object
    assert [p.get_contents().get_data() for p in pdf.pages] == [
        p.get_contents().get_data() for p in plain.pages
    ]


def test_opt_in_and_visibility():
    renderer = engine()
    hidden = """<h1 style="display:none">Hidden</h1>
        <h2 style="visibility:hidden">Invisible</h2>
        <h3 style="opacity:0">Transparent</h3>
        <h4 data-fb-bookmark="">No label</h4>
        <h4>  </h4><h5></h5><p>Body</p>"""
    pdf = read(renderer.render_pdf(f"<html {ENABLE}><body>{hidden}</body></html>", CSS))
    assert "/Outlines" not in pdf.root_object
    source = """<h1>No bookmark</h1><h3 data-fb-bookmark="Résumé">Introduction</h3>
        <p data-fb-bookmark="Not a heading">More</p>"""
    assert outline(read(renderer.render_pdf(source, CSS))) == [(1, "Résumé", 0)]
    visible = """<h1>Ready<span style="display:none">Private</span> to ship</h1>"""
    assert outline(read(renderer.render_pdf(f"<html {ENABLE}>{visible}</html>", CSS))) == [
        (1, "Ready to ship", 0)
    ]


@pytest.mark.parametrize("mode", ["fixed", "reflow", "compact", "repeat"])
def test_compiled_titles_and_page_offsets(mode):
    source = f'<body {ENABLE}><h2>{{{{name}}}}</h2><h5 class="new">Order details</h5></body>'
    names = ["Ada", "Grace"]
    if mode == "repeat":
        source = source.replace("{{name}}", "Ada")
        names[1] = names[0]
    compiled = engine().compile_pdf(source, CSS)
    if mode == "repeat":
        data = compiled.render_pdf_batch(2)
    elif mode == "fixed":
        data = compiled.render_pdf_bindings({"name": names})
    else:
        data = compiled.render_pdf_reflow_bindings(
            {"name": names}, compression="compact" if mode == "compact" else "throughput"
        )
    pdf = read(data)
    assert len(pdf.pages) == 4
    assert outline(pdf) == [
        (1, names[0], 0), (2, "Order details", 1),
        (1, names[1], 2), (2, "Order details", 3),
    ]


def test_component_label_is_preserved_in_html_and_pdf():
    from fullbleed.components import Document, Heading, Renderer

    doc = Document(Heading("June 2026", level=1, attrs={"data-fb-bookmark": "June (A)"}))
    for styles in (False, True):
        assert 'data-fb-bookmark="June (A)"' in doc.to_html(include_styles=styles)
    pdf = read(doc.render_pdf(Renderer()))
    assert [item.title for item in pdf.outline] == ["June (A)"]


def test_repeated_and_decorative_paint_is_not_a_second_title():
    source = f"""<body {ENABLE}>
        <h1 style="position:fixed">Header</h1>
        <h2 style="text-shadow:1pt 2pt 1pt #ccc">Ship today</h2>
        <h2 class="new">Ship again</h2></body>"""
    pdf = read(engine().render_pdf(source, CSS))
    assert outline(pdf) == [(1, "Header", 0), (2, "Ship today", 0), (2, "Ship again", 1)]


@pytest.mark.parametrize("profile", ["pdfua1", "pdfua2"])
def test_special_profiles_omit_outlines(profile):
    pdf = read(engine(profile).render_pdf(f"<body {ENABLE}><h1>Shipping</h1></body>", CSS))
    assert "/Outlines" not in pdf.root_object


def test_print_guide_bookmarks_go_to_the_contents_link_targets():
    folder = Path(__file__).resolve().parents[1] / "examples" / "bookmarks"
    data = fullbleed.PdfEngine().render_pdf(
        (folder / "guide.html").read_text(encoding="utf-8"),
        (folder / "guide.css").read_text(encoding="utf-8"),
    )
    pdf = read(data)
    assert len(pdf.pages) == 4
    assert pdf.root_object["/Outlines"]["/Count"] == 10
    chapters = [item for item in pdf.outline[1] if not isinstance(item, list)]
    assert [item.title for item in chapters] == [
        "Measure the scale", "Compare the tones", "Read the small print",
    ]
    targets = [ref.get_object()["/Dest"] for ref in pdf.pages[0]["/Annots"]]
    for number, chapter in enumerate(chapters, start=1):
        assert pdf.get_destination_page_number(chapter) == number
        assert any(
            dest[0] == pdf.pages[number].indirect_reference
            and abs(float(dest[3]) - float(chapter.top)) < 5
            for dest in targets
        )
