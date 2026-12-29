# SPDX-License-Identifier: MIT
"""Build both starter projects from the same custom format, without a working tree archive."""

import gzip
from io import BytesIO
from pathlib import Path
import sys
import tarfile
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent
FORMAT = Path("_extensions/fullbleed")
COMMON = [Path("_quarto.yml"), Path("LICENSE")] + [
    FORMAT / name for name in ("_extension.yml", "print_report.py", "report.html", "style.css")
]


def files(analysis):
    for path in COMMON:
        yield path.as_posix(), (ROOT / path).read_text(encoding="utf-8").encode("utf-8")
    yield (FORMAT / "LICENSE").as_posix(), (ROOT / "LICENSE").read_text(encoding="utf-8").encode("utf-8")
    folder = ROOT / "analysis" if analysis else ROOT
    document, data = ("analysis.qmd", "readings.csv") if analysis else ("report.qmd", "heat.svg")
    for name in (document, data, "requirements.txt"):
        yield name, (folder / name).read_text(encoding="utf-8").encode("utf-8")


def build(destination):
    destination.mkdir(parents=True, exist_ok=True)
    for analysis in (False, True):
        name = "fullbleed-quarto" + ("-python" if analysis else "")
        items = sorted(files(analysis))
        with ZipFile(destination / (name + ".zip"), "w") as archive:
            for path, data in items:
                entry = ZipInfo(path)
                entry.create_system = 3
                entry.external_attr = 0o100644 << 16
                archive.writestr(entry, data, compress_type=ZIP_DEFLATED)
        with (destination / (name + ".tar.gz")).open("wb") as output:
            with gzip.GzipFile(fileobj=output, mode="wb", filename="", mtime=0) as stream:
                with tarfile.open(fileobj=stream, mode="w", format=tarfile.USTAR_FORMAT) as archive:
                    for path, data in items:
                        member = tarfile.TarInfo(path)
                        member.size = len(data)
                        archive.addfile(member, BytesIO(data))


if __name__ == "__main__":
    build(Path(sys.argv[1]))
