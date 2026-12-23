"""Exercise the installed entry point through MkDocs, then read actual PDF objects."""

from __future__ import annotations

from pathlib import Path

import pypdfium2 as pdfium
import pytest
import yaml
from bs4 import BeautifulSoup
from mkdocs.commands.build import build
from mkdocs.config import load_config
from mkdocs.exceptions import Abort, PluginError
from PIL import Image
from pypdf import PdfReader

from mkdocs_fullbleed.plugin import destination

DEMO = Path(__file__).resolve().parents[1] / "example"


def generate(root, options, **config):
    cfg = {
        "site_name": "Tidal log",
        "site_url": "https://example.org/handbooks/",
        "plugins": [{"fullbleed": options}],
        **config,
    }
    path = root / "mkdocs.yml"
    path.write_text(yaml.safe_dump(cfg), encoding="utf-8")
    settings = load_config(config_file=str(path), strict=True)
    build(settings)
    return root / "site" / options.get("output_path", "handbook.pdf")


@pytest.fixture
def site(tmp_path):
    docs = tmp_path / "docs"
    (docs / "charts").mkdir(parents=True)
    (docs / "index.md").write_text(
        "# Coast\n\n[Details](charts/tide.md#review) or [Details](https://example.org/x).\n\n"
        "## Review\n\nFirst review.\n\n"
        "1. Read `Q200` and **confirm**.\n\n"
        "<p data-fullbleed-skip>omitted material</p>\n\n"
        "<p hidden>private label</p>\n\n"
        "<script>skipScript</script>\n\n"
        '<a href="javascript:void(0)">Inactive</a>\n\n'
        "![Remote caption](https://invalid.example/never-load.png)\n",
        encoding="utf-8",
    )
    (docs / "charts/tide.md").write_text(
        "# Levels\n\n## Review\n\nSecond review.\n\n[Back](../index.md#review)\n",
        encoding="utf-8",
    )
    return tmp_path


def links(page):
    return [a.get_object() for a in page.get("/Annots", [])]


def to_pages(reader, page):
    return [reader.get_page_number(a["/Dest"][0].get_object()) for a in links(page) if "/Dest" in a]


@pytest.mark.parametrize("folders", [True, False])
def test_download_link_destinations_and_selected_order(site, folders):
    options = {
        "output_path": "print/log.pdf",
        "pages": ["charts/tide.md", "index.md"],
        "paper": "Letter",
        "download_label": "Get the PDF & notes",
        "toc_depth": 2,
    }
    pdf = generate(site, options, use_directory_urls=folders)
    reader = PdfReader(pdf)
    cover, tide, coast = reader.pages
    assert tuple(cover.mediabox)[2:] == (612, 792)
    assert reader.metadata.title == "Tidal log"
    assert [o.title for o in reader.outline if not isinstance(o, list)] == [
        "Contents",
        "Levels",
        "Coast",
    ]
    assert "02 Levels" in cover.extract_text() and "03 Coast" in cover.extract_text()
    assert to_pages(reader, cover) == [1, 1, 2, 2]
    # Both sources use #review and both labels in the first paragraph say Details.
    assert to_pages(reader, tide) == [0, 2]
    assert to_pages(reader, coast) == [0, 1]
    assert links(coast)[1]["/Dest"] == links(cover)[1]["/Dest"]
    assert links(coast)[1]["/Rect"][2] < links(coast)[2]["/Rect"][0]
    assert links(coast)[2]["/A"]["/URI"] == "https://example.org/x"
    text = coast.extract_text()
    assert "Remote caption" in text
    assert any("Q200" in line and "confirm" in line for line in text.splitlines())
    assert all(
        s not in text for s in ("omitted material", "private label", "skipScript", "Get the PDF")
    )
    nested = site / "site" / ("charts/tide/index.html" if folders else "charts/tide.html")
    soup = BeautifulSoup(nested.read_text("utf-8"), "html.parser")
    download = soup.select_one(".fullbleed-download a")
    assert download.get_text() == "Get the PDF & notes"
    assert (nested.parent / download["href"]).resolve() == pdf
    assert "omitted material" in (site / "site/index.html").read_text("utf-8")
    first = pdf.read_bytes()
    assert generate(site, options, use_directory_urls=folders).read_bytes() == first


def test_subset_links_to_other_published_pages_on_the_web(site):
    pdf = generate(site, {"pages": ["index.md"]})
    reader = PdfReader(pdf)
    assert len(reader.pages) == 2
    urls = [link["/A"]["/URI"] for link in links(reader.pages[1]) if "/A" in link]
    assert urls == ["https://example.org/handbooks/charts/tide/#review", "https://example.org/x"]


def test_tall_image_reserves_space_before_following_text(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    Image.new("RGB", (640, 1800), "#123456").save(docs / "tall chart.png")
    (docs / "index.md").write_text(
        "# Counts\n\n![Chart](tall%20chart.png)\n\nEnd of chart.\n", encoding="utf-8"
    )
    pdf = generate(tmp_path, {})
    with pdfium.PdfDocument(pdf) as doc:
        assert len(doc) == 2
        page = doc[1]
        (chart,) = list(page.get_objects(filter=[pdfium.raw.FPDF_PAGEOBJ_IMAGE]))
        left, bottom, right, top = chart.get_bounds()
        assert (top - bottom) == pytest.approx(300, abs=0.2)
        assert (right - left) == pytest.approx(300 * 640 / 1800, abs=0.2)
        text = page.get_textpage()
        assert "End of chart." in text.get_text_bounded(top=bottom)
        assert "Counts" in text.get_text_bounded(bottom=top)
        text.close()
        page.close()


def test_chapters_that_span_pages_and_wrap_links(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "index.md").write_text(
        "# Intro\n\n[Go to the ending "
        + "and read the long label " * 9
        + "](finish.md)\n\n"
        + "\n\n".join(f"Row {n:03d} from the survey." for n in range(100)),
        encoding="utf-8",
    )
    (docs / "finish.md").write_text("# End\n\nLast sentinel", encoding="utf-8")
    reader = PdfReader(generate(tmp_path, {}))
    last = len(reader.pages) - 1
    assert last > 2
    assert to_pages(reader, reader.pages[0]) == [1, last]
    assert f"{last + 1:02d} End" in reader.pages[0].extract_text()
    assert to_pages(reader, reader.pages[1]).count(last) >= 2
    text = "".join(p.extract_text() for p in reader.pages)
    for n in range(100):
        assert text.count(f"Row {n:03d}") == 1
    assert "Last sentinel" in reader.pages[last].extract_text()


@pytest.mark.parametrize("pages", [["index.md", "index.md"], ["gone.md"]])
def test_bad_selection_leaves_no_book(site, pages):
    with pytest.raises(Abort):
        generate(site, {"pages": pages})
    assert not (site / "site/handbook.pdf").exists()


def test_disabled(site):
    assert not generate(site, {"enabled": False}).exists()


def test_does_not_replace_a_site_asset(site):
    (site / "docs/handbook.pdf").write_bytes(b"existing")
    with pytest.raises(Abort):
        generate(site, {})
    assert (site / "docs/handbook.pdf").read_bytes() == b"existing"


@pytest.mark.parametrize(
    "bad",
    [
        "../guide.pdf",
        "x/../guide.pdf",
        "/abs.pdf",
        "c:/out.pdf",
        "a\\b.pdf",
        "x//out.pdf",
        "con.pdf",
        "manual.html",
    ],
)
def test_output_confined_to_site(tmp_path, bad):
    with pytest.raises(PluginError):
        destination(tmp_path, bad)


def test_real_example(tmp_path):
    config = load_config(config_file=str(DEMO / "mkdocs.yml"), site_dir=str(tmp_path), strict=True)
    build(config)
    reader = PdfReader(tmp_path / "handbook.pdf")
    assert len(reader.pages) == 4
    assert to_pages(reader, reader.pages[0]) == [1] * 3 + [2] * 3 + [3] * 3
    assert 'Path("pickup.pdf").write_bytes' in reader.pages[2].extract_text()
    assert "P0300" in reader.pages[3].extract_text()
    assert "$54,060.00" in reader.pages[3].extract_text()


def test_many_pages_keep_their_printed_page_numbers(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    chapters = [f"part-{i:02d}.md" for i in range(22)]
    for n, name in enumerate(chapters):
        (docs / name).write_text(f"# Lesson {n:02d}\n\nExample {n:02d}\n", encoding="utf-8")
    reader = PdfReader(generate(tmp_path, {}, nav=chapters))
    front = len(reader.pages) - len(chapters)
    assert front >= 2
    text = "\n".join(p.extract_text() for p in reader.pages[:front])
    targets = [to for p in reader.pages[:front] for to in to_pages(reader, p)]
    assert targets == list(range(front, len(reader.pages)))
    for n, index in enumerate(targets):
        assert f"{index + 1:02d} Lesson {n:02d}" in text
        assert f"Example {n:02d}" in reader.pages[index].extract_text()


def test_drafts_and_omitted_pages_are_left_out(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    for name in ("index", "draft", "orphan"):
        (docs / f"{name}.md").write_text(f"# {name}\n\nText for {name}", encoding="utf-8")
    pdf = generate(tmp_path, {}, draft_docs="draft.md", nav=["index.md"])
    reader = PdfReader(pdf)
    assert len(reader.pages) == 2
    assert "Text for index" in reader.pages[1].extract_text()
    with pytest.raises(Abort):
        generate(tmp_path, {"pages": ["draft.md"]}, draft_docs="draft.md", nav=["index.md"])


def test_material_style_tabs_print_the_code_and_both_labels(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "index.md").write_text(
        '# Setup\n\n<div class="tabbed-set"><div class="tabbed-labels">'
        "<label>Unix</label><label>Windows</label></div>"
        '<div class="tabbed-content"><div class="tabbed-block">'
        "<pre><code><span>echo </span>&quot;hello&quot;</code></pre></div>"
        '<div class="tabbed-block"><p>Write-Output hello</p></div></div></div>',
        encoding="utf-8",
    )
    text = PdfReader(generate(tmp_path, {})).pages[1].extract_text()
    assert (
        text.index("Unix")
        < text.index('echo "hello"')
        < text.index("Windows")
        < text.index("Write-Output")
    )


def test_missing_local_image_is_a_build_error(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "index.md").write_text('# Lab\n\n<img src="absent.png" alt="Plot">', encoding="utf-8")
    with pytest.raises(Abort):
        generate(tmp_path, {})
    assert not (tmp_path / "site/handbook.pdf").exists()


def test_bad_local_image_is_a_build_error(tmp_path):
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "index.md").write_text("# Lab\n\n![Plot](plot.png)", encoding="utf-8")
    (docs / "plot.png").write_bytes(b"just a label")
    with pytest.raises(Abort):
        generate(tmp_path, {})
    assert not (tmp_path / "site/handbook.pdf").exists()
