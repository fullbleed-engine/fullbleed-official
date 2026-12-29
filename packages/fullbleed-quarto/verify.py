# SPDX-License-Identifier: MIT
"""Build, install and render the Quarto projects. Run with the test tools from CI."""

from contextlib import contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
from importlib.metadata import version
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import urlsplit
from zipfile import ZipFile

import fullbleed
from pypdf import PdfReader

import bundle


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def quarto(folder, *args):
    subprocess.run(["quarto", *args], check=True, cwd=folder, timeout=480,
                   env={**os.environ, "QUARTO_PYTHON": sys.executable})


@contextmanager
def install_url(dest):
    """Exercise Quarto's URL resolver with the exact archive in both README commands."""
    guide = (bundle.ROOT / "README.md").read_text(encoding="utf-8").splitlines()
    commands = ("quarto use template ", "quarto add ")
    urls = []
    for command in commands:
        url, = [line.removeprefix(command) for line in guide if line.startswith(command)]
        urls.append(url)
    assert urls[0] == urls[1]
    path = urlsplit(urls[0]).path
    # Generic remote sources are saved as extension.zip even for a .tar.gz URL.
    assert path.endswith("/fullbleed-quarto.zip")
    data = (dest / "fullbleed-quarto.zip").read_bytes()

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != path:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/zip")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}{path}"
        finally:
            server.shutdown()
            worker.join()


def inspect(pdf, title, count):
    doc = PdfReader(pdf)
    assert len(doc.pages) == count and doc.metadata.title == title
    text = []
    for i, page in enumerate(doc.pages, 1):
        assert abs(page.mediabox.width - 595.28) < .1 and abs(page.mediabox.height - 841.89) < .1
        line = " ".join(page.extract_text().split())
        assert f"{i} / {count}" in line
        assert not any(bad in line for bad in ("?@fig-", "Decimal(", "Traceback", "plt.show("))
        text.append(line)
    return text


def project(dest, folder, analysis, source):
    name = "fullbleed-quarto" + ("-python" if analysis else "")
    stem = "analysis" if analysis else "report"
    folder.mkdir()
    quarto(folder, "use", "template", source, "--no-prompt")
    with ZipFile(dest / (name + ".zip")) as archive:
        sources = dict(bundle.files(analysis))
        assert sorted(archive.namelist()) == sorted(sources)
        for path, data in sources.items():
            assert archive.read(path) == data
            if path != "LICENSE":
                assert (folder / path).read_bytes() == data

    def render(*args):
        quarto(folder, "render", *args)
        return folder / "_output" / (stem + ".pdf")

    pdf = render()
    html = pdf.with_suffix(".html")
    content = html.read_text(encoding="utf-8")
    assert "data:image/" in content and 'href="style.css"' not in content
    assert 'name="fullbleed-format"' in content
    if analysis:
        text, = inspect(pdf, "Evening temperatures", 1)
        assert "largest gap in Figure 1 was 3.7 °C" in text and "final gap was 3.6 °C" in text
        assert "00:00 26.0 22.4 3.6" in text
        first_plot = PdfReader(pdf).pages[0].images[0].data
    else:
        first, second = inspect(pdf, "The city after sunset", 2)
        assert "Figure 1: Hourly" in first and "3.6 °C" in first and "Behind the curves" not in first
        assert "Table 1: Paired readings" in second and "00:00 26.0 22.4 3.6" in second
        assert "Figure 1" in first and "Behind the curves" in second
        assert "data:image/svg+xml" in content

    original = sha(pdf)
    for path in [pdf, html]:
        shutil.copyfile(path, dest / path.name)
    pages = fullbleed.PdfEngine().render_finalized_pdf_image_pages(str(pdf), dpi=128)
    assert len(pages) == (1 if analysis else 2)
    for i, data in enumerate(pages, 1):
        assert data.startswith(b"\x89PNG")
        (dest / f"{stem}-{i}.png").write_bytes(data)

    if analysis:
        data = folder / "readings.csv"
        data.write_text(data.read_text(encoding="utf-8").replace("26.0,22.4", "26.0,20.4"),
                        encoding="utf-8")
        render("analysis.qmd")
        text, = inspect(pdf, "Evening temperatures", 1)
        assert text.count("5.6") == 3 and "00:00 26.0 20.4 5.6" in text
        assert first_plot != PdfReader(pdf).pages[0].images[0].data
    else:
        render("report.qmd")
        assert sha(pdf) == original
        source = folder / "report.qmd"
        source.write_text(source.read_text(encoding="utf-8").replace("Avery Lin", "Jun Park"),
                          encoding="utf-8")
        render("report.qmd")
        assert "JUN PARK" in inspect(pdf, "The city after sunset", 2)[0].upper()
    assert sha(pdf) != original
    return {"pdf": original, "edited": sha(pdf), "pages": len(pages)}


def existing_project(source, folder):
    folder.mkdir()
    quarto(folder, "add", source, "--no-prompt")
    shutil.copyfile(bundle.ROOT / "_quarto.yml", folder / "_quarto.yml")
    (folder / "team").mkdir()
    (folder / "team/notes.qmd").write_text(
        "---\ntitle: 'Field notes'\n---\n\nA nested document.\n", encoding="utf-8")
    # Quarto's default Python can differ from the one on PATH on Windows.
    empty = folder.parent / "without fullbleed"
    subprocess.run([sys.executable, "-m", "venv", "--without-pip", str(empty)], check=True)
    other_python = empty / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    subprocess.run(["quarto", "render", "team/notes.qmd"], check=True, cwd=folder,
                   env={**os.environ, "QUARTO_PYTHON": str(other_python)}, timeout=400)
    pdf = folder / "_output/team/notes.pdf"
    assert "A nested document." in inspect(pdf, "Field notes", 1)[0]


def main(dest):
    dest.mkdir(parents=True, exist_ok=False)
    bundle.build(dest)
    with TemporaryDirectory(prefix="print proof ") as temp:
        work = Path(temp)
        with install_url(dest) as url:
            plain = project(dest, work / "field notes", False, url)
            existing_project(url, work / "existing")
        archive = dest / "fullbleed-quarto-python.tar.gz"
        analysis = project(dest, work / "from data", True, str(archive))
    result = {
        "quarto": subprocess.check_output(["quarto", "--version"], text=True).strip(),
        "fullbleed": version("fullbleed"), "python": sys.version.split()[0],
        "pypdf": version("pypdf"), "report": plain, "analysis": analysis,
        "sha256": {p.name: sha(p) for p in sorted(dest.iterdir())},
    }
    (dest / "verification.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
