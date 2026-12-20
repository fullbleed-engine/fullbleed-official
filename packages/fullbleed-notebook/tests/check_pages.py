"""Rasterize the two sample exports and check both series survive printing."""

import hashlib
import sys
from pathlib import Path

import pypdfium2 as pdfium


def check(root, name, expected_pages):
    pdf = root / f"{name}.pdf"
    print(name, hashlib.sha256(pdf.read_bytes()).hexdigest())
    with pdfium.PdfDocument(pdf) as document:
        assert len(document) == expected_pages
        for i, page in enumerate(document, 1):
            bitmap = page.render(scale=1.5)
            image = bitmap.to_pil().convert("RGB")
            image.save(root / f"{name}-{i}.png")
            assert min(image.convert("L").getextrema()) < 80, "Blank page"
            if i == 1:
                counts = {rgb: n for n, rgb in image.getcolors(image.width * image.height)}
                for rgb in ((18, 120, 106), (234, 114, 69)):
                    assert counts.get(rgb, 0) > 1000, f"Missing chart segment {rgb}"
            bitmap.close()
            page.close()


if __name__ == "__main__":
    check(Path(sys.argv[1]), "harbor", 1)
    check(Path(sys.argv[1]), "harbor-code", 2)
