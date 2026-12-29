"""End-to-end tests. Install the wheel first so Sphinx must discover the builder."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

import pypdfium2 as pdfium
import pytest
from docutils import nodes
from pypdf import PdfReader

from sphinx_fullbleed.document import destination, image_markup
from sphinx_fullbleed.navigation import Run, compact, match_links

EXAMPLE = Path(__file__).resolve().parents[1] / "example"


def build(source, out, *args, builder="fullbleed", error="", make=False):
    call = [sys.executable, "-I", "-m", "sphinx", "-M" if make else "-b", builder, source, out]
    run = subprocess.run(
        [*call, "-W", "-j", "2", *args],
        check=False,
        text=True,
        encoding="utf-8",
        errors="replace",
        env={**os.environ, "PYTHONUTF8": "1", "NO_COLOR": "1"},
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=120,
    )
    if error:
        assert run.returncode != 0 and error in run.stdout, run.stdout
    else:
        assert run.returncode == 0, run.stdout


def links(book, index):
    result = []
    for ref in book.pages[index].get("/Annots", []):
        item = ref.get_object()
        assert item["/Subtype"] == "/Link"
        x, y, right, top = map(float, item["/Rect"])
        box = book.pages[index].mediabox
        assert 0 <= x < right <= float(box.width)
        assert 0 <= y < top <= float(box.height)
        if "/A" in item:
            assert item["/A"]["/S"] == "/URI"
            result.append(item["/A"]["/URI"])
        else:
            result.append(book.get_page_number(item["/Dest"][0].get_object()))
    return result


def example(tmp_path):
    return shutil.copytree(
        EXAMPLE, tmp_path / "docs with spaces", ignore=shutil.ignore_patterns("_build")
    )


def test_installed_example(tmp_path):
    source, out = example(tmp_path), tmp_path / "print"
    build(source, out)
    path = out / "handbook.pdf"
    first = path.read_bytes()
    book = PdfReader(path)
    assert len(book.pages) == 4
    assert book.metadata.title == "Soundwalk"
    assert [e.title for e in book.outline if not isinstance(e, list)] == [
        "Contents",
        "Listen to a place",
        "Read the meter",
        "Keep a listening log",
    ]
    assert [i.title for group in book.outline if isinstance(group, list) for i in group] == [
        "Three distances",
        "A matched pair",
        "Leave room for the bell",
        "Name the takes",
        "Listen again",
    ]
    assert links(book, 0) == [1, 2, 3]
    assert links(book, 1) == [0, 2]
    assert links(book, 2) == [0, 3]
    assert links(book, 3) == [0, "https://docs.python.org/3/library/wave.html", 1, 2]
    cover, start, meter, log = [compact(page.extract_text()) for page in book.pages]
    assert "02Listentoaplace03Readthemeter04Keepalisteninglog" in cover
    assert "Circlethesound" in start and "SOUNDWALK/FIELDNOTES" in start
    assert "Bicyclebell" in meter and "00:23" in meter
    assert "Desc" not in log and "take_name(stop,number)" in log
    assert 'returnf"{stop}-{number:02d}.wav"' in log
    with pdfium.PdfDocument(first) as pdf:
        for i in [0, 2]:
            # Check that the chart paints, even if the text caption succeeds.
            pixels = pdf[i].render(scale=1.5).to_pil().convert("RGB")
            assert sum(n for n, c in pixels.getcolors(2**24) if c == (81, 63, 153)) > 200
    build(source, out)
    assert path.read_bytes() == first


def test_markdown_and_html(tmp_path):
    src, out = tmp_path / "source", tmp_path / "output"
    src.mkdir()
    (src / "conf.py").write_text(
        'project = "Practice"\nextensions = ["myst_parser", "sphinx_fullbleed"]\n'
        'fullbleed_paper = "Letter"\nfullbleed_filename = "Desk copy.pdf"\n'
        'fullbleed_title = "Setup & support"\n',
        encoding="utf8",
    )
    (src / "index.md").write_text(
        "# Quick start\n\nInstall **this**.\n\n[Second page](how.md)\n\n"
        "```{toctree}\n:hidden:\n\nhow\n```\n",
        encoding="utf8",
    )
    (src / "how.md").write_text("# How to run\n\n`cmd` and **bold**.\n", encoding="utf8")
    build(src, out, make=True)
    book = PdfReader(out / "fullbleed" / "Desk copy.pdf")
    assert len(book.pages) == 3 and book.metadata.title == "Setup & support"
    assert tuple(map(float, book.pages[0].mediabox[2:])) == pytest.approx((612, 792), abs=0.2)
    assert links(book, 1) == [0, 2]
    assert "cmdandbold." in compact(book.pages[2].extract_text())
    build(src, out, make=True, builder="html")
    assert 'href="how.html"' in (out / "html" / "index.html").read_text("utf8")
    assert not list((out / "html").glob("*.pdf"))


def test_nested_navigation_and_incremental_update(tmp_path):
    src, out = tmp_path / "docs", tmp_path / "build"
    (src / "guide").mkdir(parents=True)
    (src / "conf.py").write_text(
        "project = 'Product manual'\nroot_doc = 'start'\n", encoding="utf8"
    )
    (src / "start.rst").write_text(
        "Directory\n=========\n\n.. toctree::\n\n   guide/intro\n   end\n", encoding="utf8"
    )
    (src / "guide" / "intro.rst").write_text(
        "Getting started\n===============\n\n.. only:: pdf\n\n   For paper\n\n"
        ".. only:: html\n\n   For screen\n\n.. toctree::\n   :hidden:\n\n   extra\n\n"
        "Compare :ref:`left <one>` with :ref:`right <two>` and :doc:`/start`.\n"
        "\n.. raw:: html\n\n   <p>Never print raw HTML</p>\n"
        "\n.. image:: https://example.invalid/not-downloaded.png\n   :alt: Offline fallback\n",
        encoding="utf8",
    )
    extra = src / "guide" / "extra.rst"
    extra.write_text(
        "In depth\n========\n\n.. _one:\n\nOptions\n-------\n\nFirst group.\n", encoding="utf8"
    )
    (src / "end.rst").write_text(
        "Last page\n=========\n\n.. _two:\n\nOptions\n-------\n\nDone.\n", encoding="utf8"
    )
    (src / "archive.rst").write_text(":orphan:\n\nRetired\n=======\n\nOld text.\n", encoding="utf8")
    build(src, out)
    path = out / "handbook.pdf"
    book = PdfReader(path)
    assert len(book.pages) == 4
    all_text = compact("".join(p.extract_text() for p in book.pages))
    assert "Forpaper" in all_text and "Offlinefallback" in all_text
    assert all(s not in all_text for s in ("Neverprint", "Forscreen", "Oldtext", "Retired"))
    assert links(book, 1) == [0, 2, 3, 0]
    with extra.open("a", encoding="utf8") as stream:
        stream.write("\n\n".join(f"\nEntry {i}. A line of instructions." for i in range(75)))
    build(src, out)
    book = PdfReader(path)
    last = len(book.pages) - 1
    assert last > 3 and links(book, 1) == [0, 2, last, 0]
    assert f"{last + 1:02d}Lastpage" in compact(book.pages[0].extract_text())
    assert "Entry74." in compact(book.pages[last - 1].extract_text())


def test_long_contents(tmp_path):
    src, out = tmp_path / "docs", tmp_path / "build"
    src.mkdir()
    (src / "conf.py").write_text("project = 'Parts'\n", encoding="utf8")
    parts = [f"part-{i:02d}" for i in range(27)]
    (src / "index.rst").write_text(
        "Directory\n=========\n\n.. toctree::\n\n   " + "\n   ".join(parts) + "\n", encoding="utf8"
    )
    for part in parts:
        (src / (part + ".rst")).write_text(
            f"{part}\n=======\n\nText for {part}.\n", encoding="utf8"
        )
    build(src, out)
    book = PdfReader(out / "handbook.pdf")
    n = len(book.pages) - len(parts)
    assert n > 1
    assert [dest for i in range(n) for dest in links(book, i)] == list(range(n, len(book.pages)))
    toc = compact("".join(p.extract_text() for p in book.pages[:n]))
    for index, part in enumerate(parts, n):
        assert f"{index + 1:02d}{part}" in toc
        assert "Textfor" + part in compact(book.pages[index].extract_text())


@pytest.mark.parametrize(
    ("override", "error"),
    [
        ("fullbleed_filename=../escape.pdf", "fullbleed_filename"),
        ("fullbleed_paper=Tabloid", "fullbleed_paper"),
        ("fullbleed_cover_image=../escape.png", "image outside source"),
        ("fullbleed_fonts=unknown.ttf", "unknown.ttf"),
        ("fullbleed_css=absent.css", "absent.css"),
    ],
)
def test_output_protected(tmp_path, override, error):
    src, out = example(tmp_path), tmp_path / "out"
    out.mkdir()
    (out / "handbook.pdf").write_bytes(b"known good")
    build(src, out, "-D", override, error=error)
    assert not (tmp_path / "escape.pdf").exists()
    assert (out / "handbook.pdf").read_bytes() == b"known good"
    assert not list(out.glob("*.tmp"))


def test_image_validation(tmp_path):
    from PIL import Image

    Image.new("RGB", (8, 8), "green").save(tmp_path / "file.jpg")
    assert "data:image/jpeg" in image_markup(tmp_path, {"uri": "file.jpg"})
    assert image_markup(tmp_path, {"uri": "data:text/plain,x", "alt": "A & B"}) == "A &amp; B"
    (tmp_path / "bad.jpg").write_bytes(b"<html>")
    with pytest.raises(ValueError, match="valid PNG or JPEG"):
        image_markup(tmp_path, {"uri": "bad.jpg"})


def test_repeated_link_labels():
    for href in (
        "file:///secret",
        "javascript:alert(1)",
        "//example.org",
        "ftp://a.com",
        "https://person@example.org",
    ):
        assert destination("guide/start", nodes.reference(refuri=href)) is None
    assert destination("guide/start", nodes.reference(refuri="../page.html#section")) == (
        "page",
        "section",
    )
    runs = [Run(1, "guide", x, 10, x + 12, 20) for x in (12, 44)]
    assert list(match_links(runs, "guideguide", [(5, 10, "correct")])) == [([runs[1]], "correct")]
    assert not list(match_links(runs, "guide", [(0, 5, "wrong")]))


def test_quickstart_with_autodoc(tmp_path):
    src, out = tmp_path / "sources", tmp_path / "build"
    subprocess.run(
        [
            sys.executable,
            "-I",
            "-m",
            "sphinx.cmd.quickstart",
            "-q",
            "-p",
            "Compute",
            "-a",
            "Letters",
            "--ext-autodoc",
            str(src),
        ],
        check=True,
        timeout=60,
    )
    (src / "index.rst").write_text(
        "Reference\n=========\n\nSee :py:func:`math.trunc`.\n\n.. autofunction:: math.trunc\n",
        encoding="utf8",
    )
    build(src, out)
    book = PdfReader(out / "handbook.pdf")
    assert len(book.pages) == 2 and links(book, 1) == [0, 1]
    text = compact(book.pages[1].extract_text()).lower()
    assert "math.trunc(" in text and "integral" in text
