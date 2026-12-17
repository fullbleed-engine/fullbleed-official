"""Exercise the local PDF comparison with the installed engine and a real baseline."""
from io import BytesIO
import json
from pathlib import Path
import runpy

from pypdf import PdfReader
import pytest

FOLDER = Path(__file__).resolve().parents[1] / "examples" / "weasyprint_migration"
BASELINE = FOLDER / "weasyprint.pdf"


@pytest.fixture(scope="module")
def review():
    pytest.importorskip("pypdfium2")
    pytest.importorskip("PIL")
    return runpy.run_path(str(FOLDER / "review.py"))


def test_migration_example_finds_and_restores_a_moved_row(review, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    assert "WeasyPrint 70" in PdfReader(BASELINE).metadata.producer
    args = [str(BASELINE), "--html", str(FOLDER / "transfer.html"), "--require-each", "Studio transfer"]
    assert review["main"]([*args, "--out", "before"]) == 1
    first = json.loads((tmp_path / "before/checks.json").read_bytes())
    assert first["page_counts"] == [2, 2]
    assert [p["moved_lines"] for p in first["pages"]] == [1, 1]
    assert all(p["reasons"] == ["Extracted text changed"] for p in first["pages"])
    html = (tmp_path / "before/review.html").read_text(encoding="utf-8")
    assert "0356 Binding posts, nickel" in html

    assert review["main"]([*args, "--css", str(FOLDER / "fit.css"), "--out", "after"]) == 0
    result = json.loads((tmp_path / "after/checks.json").read_bytes())
    assert result["ok"] and result["missing_codepoints"] == []
    assert result["page_counts"] == [2, 2]
    for page in result["pages"]:
        assert page["same_text"] and page["changed_pixels"] > 0
        assert page["after"]["markers"] == ["contrast found"]
    for directory, index in (("before", 1), ("after", 0)):
        doc = PdfReader(tmp_path / directory / "candidate.pdf")
        text = [p.extract_text() for p in doc.pages]
        assert all("Studio transfer" in t for t in text)
        assert [i for i, t in enumerate(text) if "0356" in t] == [index]
        assert sum(t.count("End of transfer") for t in text) == 1
    assert Path.cwd() == tmp_path


def render(review, tmp_path, markup, css=""):
    path = tmp_path / "sample.html"
    path.write_text(
        "<!doctype html><style>@page{size:220pt 140pt;margin:12pt}"
        'body{margin:0;font:12pt "Noto Sans"}' + css + "</style>" + markup,
        encoding="utf-8",
    )
    return review["render_html"](path, None, [])[0]


def test_identical_pdfs_and_repeated_labels(review, tmp_path):
    pdf = BASELINE.read_bytes()
    result, _ = review["compare"](pdf, pdf, max_diff=0, markers=["Studio transfer"])
    assert all(not page["reasons"] and page["changed_pixels"] == 0 for page in result["pages"])
    assert review["unique_lines"]([["Label", "A"], ["Label", "B", "B"]]) == {"A": 1}


def test_missing_page_and_unequal_sizes_never_compare_cropped_images(review, tmp_path):
    one = render(review, tmp_path, "A")
    two = BASELINE.read_bytes()
    for left, right, reason in ((one, two, "Extra page"), (two, one, "Missing page")):
        checks, views = review["compare"](left, right)
        assert checks["pages"][1]["reasons"] == [reason]
        assert "Page dimensions changed" in checks["pages"][0]["reasons"]
        assert all(row["changed_pixels"] is None for row in checks["pages"])
        assert all(v["images"][2] is None for v in views)


def test_marker_present_in_extraction_can_be_invisible(review, tmp_path):
    visible = render(review, tmp_path, "Heading")
    blank = render(review, tmp_path, "Heading", "body{color:white;background:white}")
    assert "Heading" in PdfReader(BytesIO(blank)).pages[0].extract_text()
    checks, _ = review["compare"](visible, blank, markers=["Heading", "Absent"], max_diff=0)
    page = checks["pages"][0]
    assert page["same_text"]
    assert page["after"]["markers"] == ["flat background", "missing"]
    assert "Pixel difference exceeds limit" in page["reasons"]


def test_existing_folder_and_invalid_arguments_fail_without_overwriting(review, tmp_path):
    args = [str(BASELINE), "--pdf", str(BASELINE)]
    keep = tmp_path / "checks.json"
    keep.write_bytes(b"reviewed")
    for options in (["--out", str(tmp_path)], ["--max-diff", "nan"], ["--css", "bad.css"],
                    ["--dpi", "0"], ["--require-each", "   "]):
        with pytest.raises(SystemExit) as raised:
            review["main"]([*args, *options])
        assert raised.value.code == 2
    assert keep.read_bytes() == b"reviewed"


def test_markup_is_text_and_missing_glyphs_are_reported(review, tmp_path):
    template = tmp_path / "input.html"
    template.write_text("<p>Order &#x10FFFF;</p>", encoding="utf-8")
    dest = tmp_path / "review"
    label = "</script><b>example</b>"
    assert review["main"]([str(BASELINE), "--html", str(template), "--require-each", label,
                           "--out", str(dest)]) == 1
    page = (dest / "review.html").read_text(encoding="utf-8")
    assert label not in page
    report = json.loads((dest / "checks.json").read_bytes())
    assert report["missing_codepoints"] == ["U+10FFFF"] and not report["ok"]
