"""Check the sample PDF as a reader sees it, including margin boxes and record IDs."""
from contextlib import closing
from pathlib import Path
import re
import runpy

import pypdfium2 as pdfium


SURVEY = Path(__file__).resolve().parents[1] / "examples" / "shorebirds" / "survey.py"


def _read(pdf):
    with pdfium.PdfDocument(pdf) as doc:
        pages = []
        for page in doc:
            with closing(page.get_textpage()) as text:
                width, height = page.get_size()
                title = text.get_text_bounded(0, height - 44, width, height)
                body = " ".join(text.get_text_bounded().split())
                pages.append((width, height, " ".join(title.split()), body))
            page.close()
    return pages


def test_shorebird_log_continues_in_order_and_changes_paper(tmp_path):
    survey = runpy.run_path(str(SURVEY))
    data = survey["render"]()
    (tmp_path / "shorebirds.pdf").write_bytes(data)
    pages = _read(data)
    assert len(pages) == 5
    assert [(round(w), round(h)) for w, h, _, _ in pages] == [(595, 842)] * 4 + [(842, 595)]
    for index, (_, _, _, text) in enumerate(pages, 1):
        assert f"Sample data {index} / 5" in text
        if index < 5:
            assert text.count("Record Time Species Count Change") == 1
    assert [title for _, _, title, _ in pages] == [
        "TIDELANDS / SURVEY 07",
        "TIDELANDS / SURVEY 07 North inlet",
        "TIDELANDS / SURVEY 07",
        "TIDELANDS / SURVEY 07 Salt flats",
        "TIDELANDS / SURVEY 07 Survey summary",
    ]
    records = re.findall(r"\b[NS]-\d{3}\b", " ".join(page[3] for page in pages))
    assert records == [f"{site}-{n:03}" for site in "NS" for n in range(1, 61)]
    assert "N-001 06:00 Dunlin 23" in pages[0][3]
    assert "S-060 08:30 Least sandpiper 49 +1" in pages[3][3]
    summary = pages[-1][3]
    assert "All species 251 259 302 329 350 311" in summary
    notes = ["1. A bird seen again", "2. Compare the same species", "3. The highest counts"]
    positions = [summary.index(note) for note in notes]
    assert positions == sorted(positions)
    assert all(summary.count(note) == 1 for note in notes)
    assert "both scans. 2. Compare" in summary
    assert summary.count("different half hours.") == 1
