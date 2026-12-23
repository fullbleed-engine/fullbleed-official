"""Independently rasterize the installed plugin's sample and inspect the links."""

from __future__ import annotations

import hashlib
import json
import sys
from importlib.metadata import version
from pathlib import Path

import pypdfium2 as pdfium
from pypdf import PdfReader


def check(pdf: Path):
    proof = pdf.parent / "proof"
    proof.mkdir(exist_ok=True)
    reader = PdfReader(pdf)
    assert len(reader.pages) == 4 and reader.metadata.title == "Print room handbook"
    record = {
        "sha256": hashlib.sha256(pdf.read_bytes()).hexdigest(),
        "packages": {
            name: version(name)
            for name in ("mkdocs-fullbleed", "fullbleed", "mkdocs", "pypdf", "pypdfium2")
        },
        "pages": [],
    }
    samples = ("Set up the proof", "templates/invoice.css", "pickup.pdf", "54,060.00")
    with pdfium.PdfDocument(pdf) as document:
        for n, page in enumerate(document):
            bitmap = page.render(scale=1.5)
            image = bitmap.to_pil().convert("RGB")
            path = proof / f"page-{n + 1}.png"
            image.save(path)
            histogram = {rgb: count for count, rgb in image.getcolors(image.width * image.height)}
            assert histogram.get((32, 46, 84), 0) > 1500, "Missing navy cover or chapter rule"
            text = page.get_textpage()
            assert samples[n] in text.get_text_bounded()
            jumps, urls = [], []
            for ref in reader.pages[n]["/Annots"]:
                link = ref.get_object()
                x0, y0, x1, y1 = map(float, link["/Rect"])
                assert 0 <= x0 < x1 <= page.get_width()
                assert 0 <= y0 < y1 <= page.get_height()
                assert text.get_text_bounded(x0, y0, x1, y1).strip(), "Link does not cover any text"
                if "/Dest" in link:
                    dest = reader.get_page_number(link["/Dest"][0].get_object())
                    assert 0 <= dest < 4
                    jumps.append(dest + 1)
                else:
                    urls.append(str(link["/A"]["/URI"]))
            if n == 0:
                assert jumps == [2] * 3 + [3] * 3 + [4] * 3
            else:
                assert jumps[0] == 1
            record["pages"].append(
                {
                    "page": n + 1,
                    "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                    "destinations": jumps,
                    "urls": urls,
                }
            )
            text.close()
            bitmap.close()
            page.close()
    assert record["pages"][1]["urls"] == ["https://docs.astral.sh/uv/"]
    assert 2 in record["pages"][3]["destinations"]
    print(record["sha256"])
    (proof / "check.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
