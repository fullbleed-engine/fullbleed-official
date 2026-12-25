#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Build a CLI archive, verify its bytes, and exercise the extracted program."""

import argparse
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory
import tomllib
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))
NAME = MANIFEST["package"]["name"]
VERSION = MANIFEST["package"]["version"]
ENGINE = MANIFEST["dependencies"]["fullbleed"]["version"].removeprefix("=")
PROGRAM = NAME + (".exe" if sys.platform == "win32" else "")
TARGETS = {
    "x86_64-unknown-linux-musl": "linux-x86_64",
    "aarch64-unknown-linux-musl": "linux-arm64",
    "x86_64-apple-darwin": "macos-x86_64",
    "aarch64-apple-darwin": "macos-arm64",
    "x86_64-pc-windows-msvc": "windows-x86_64",
    "aarch64-pc-windows-msvc": "windows-arm64",
}


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def digest(data):
    return sha256(data).hexdigest()


def archive(binary, output, label):
    base = f"{NAME}-{VERSION}-{label}"
    # Keep the one-file example and the editable demo on the same source.
    html = (ROOT / "assets/invoice.html").read_bytes()
    css = (ROOT / "assets/invoice.css").read_bytes()
    require(html.count(b"</head>") == 1 and b"</style" not in css.lower(), "invoice template")
    files = {
        PROGRAM: binary.read_bytes(),
        "northstar.html": html.replace(b"</head>", b"<style>\n" + css + b"</style></head>"),
    }
    for name in ["LICENSE", "THIRD_PARTY_LICENSES.md", "README.md"]:
        files[name] = (ROOT / name).read_bytes()
    windows = label.startswith("windows")
    dest = output / (base + (".zip" if windows else ".tar.gz"))
    if windows:
        with ZipFile(dest, "x", compression=ZIP_DEFLATED) as z:
            for name, data in files.items():
                z.writestr(ZipInfo(f"{base}/{name}"), data, compress_type=ZIP_DEFLATED)
        with ZipFile(dest) as z:
            packed = {name: z.read(name) for name in z.namelist()}
    else:
        import gzip
        with dest.open("xb") as f, gzip.GzipFile(filename="", fileobj=f, mode="wb", mtime=0) as stream:
            with tarfile.open(fileobj=stream, mode="w") as t:
                for name, data in files.items():
                    item = tarfile.TarInfo(f"{base}/{name}")
                    item.size = len(data)
                    item.mode = 0o755 if name == PROGRAM else 0o644
                    t.addfile(item, io.BytesIO(data))
        with tarfile.open(dest) as t:
            require(t.getmember(f"{base}/{PROGRAM}").mode == 0o755, "executable bit")
            packed = {item.name: t.extractfile(item).read() for item in t}
    require(packed == {f"{base}/{k}": v for k, v in files.items()}, "archive contents")
    return dest, packed[f"{base}/{PROGRAM}"], packed[f"{base}/northstar.html"]


def verify(exe, cwd, samples, pandoc, example):
    checks = []

    def run(*args, stdin=b"", status=0, env=None):
        result = subprocess.run(
            [exe, *args], cwd=cwd, input=stdin, capture_output=True, timeout=90,
            env={**os.environ, **(env or {})},
        )
        require(result.returncode == status, (args, result.returncode, result.stderr[:360]))
        if status:
            require(result.stderr and not result.stdout, "failure must leave stdout empty")
        checks.append([*args, status])
        return result.stdout

    version = run("--version").decode().strip()
    require(version == f"{NAME} {VERSION} (Fullbleed {ENGINE})", "wrong engine")
    help_text = run("--help")
    require(b"stdin" in help_text and run() == help_text, "first launch help")
    require(list(cwd.iterdir()) == [exe], "first launch wrote files")
    require(b"Inter-OFL" in run("--licenses"), "license text")
    (cwd / "northstar.html").write_bytes(example)
    run("northstar.html")
    run("demo", "Northstar Studio")
    demo = cwd / "Northstar Studio"
    html = (demo / "invoice.html").read_bytes()
    css = (demo / "invoice.css").read_bytes()
    pdf = (demo / "invoice.pdf").read_bytes()
    png = (demo / "preview/page-1.png").read_bytes()
    require((cwd / "northstar.pdf").read_bytes() == pdf, "one-file example differs from demo")
    require((cwd / "northstar.html").read_bytes() == example, "example source changed")
    require(html == (ROOT / "assets/invoice.html").read_bytes(), "HTML bytes")
    require(css == (ROOT / "assets/invoice.css").read_bytes(), "CSS bytes")
    require(pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF"), "invoice PDF")
    require(png.startswith(b"\x89PNG\r\n\x1a\n"), "invoice PNG")
    w, h = struct.unpack(">II", png[16:24])
    require(780 < w < 810 and 1100 < h < 1150, "preview size")
    run("demo", "Northstar Studio", status=1)
    run("Northstar Studio/invoice.html", "copy.pdf", "--css", "Northstar Studio/invoice.css")
    require((cwd / "copy.pdf").read_bytes() == pdf, "editable demo")
    source = demo / "April.draft.HTML"
    source.write_bytes(html)
    run("Northstar Studio/April.draft.HTML", "--css", "Northstar Studio/invoice.css")
    inferred = demo / "April.draft.pdf"
    require(inferred.read_bytes() == pdf, "one-file print or stylesheet changed output")
    run("Northstar Studio/April.draft.HTML", status=1)
    require(inferred.read_bytes() == pdf and source.read_bytes() == html, "overwrote a file")
    run("-", stdin=html, status=2)
    pipe = run("-", "-", "--css", "Northstar Studio/invoice.css", stdin=html)
    require(pipe == pdf, "binary stdin and stdout")
    run("-", "copy.pdf", stdin=b"something else", status=1)
    require((cwd / "copy.pdf").read_bytes() == pdf, "overwrote a PDF")
    run("-", "bad.pdf", "--preview", "Northstar Studio", stdin=html, status=1)
    require(not (cwd / "bad.pdf").exists(), "existing preview directory")
    run("-", "bad.pdf", stdin="<p>\U0010ffff</p>".encode(), status=1)
    require(not (cwd / "bad.pdf").exists(), "missing glyph leaked PDF")

    order = b"<div>Bluebird Studio</div><div>Invoice two</div>"
    (cwd / "paper.css").write_text("@page{size:4in 3in;margin:0.25in}", encoding="utf8")
    (cwd / "break.css").write_text("div:first-child{break-after:page}", encoding="utf8")
    opts = ["--css", "paper.css", "--css", "break.css"]
    run("-", "limited.pdf", *opts, "--max-pages", "1", stdin=order, status=1)
    require(not (cwd / "limited.pdf").exists(), "page limit leaked PDF")
    run("-", "two.pdf", *opts, "--preview", "pages", "--dpi", "144", stdin=order)
    pages = sorted((cwd / "pages").glob("*.png"))
    require([p.name for p in pages] == ["page-1.png", "page-2.png"], "page count")
    for page in pages:
        require(struct.unpack(">II", page.read_bytes()[16:24]) == (576, 432), "DPI or paper")
    run("-", "x.pdf", "--dpi", "144", stdin=order, status=2)
    require(not (cwd / "x.pdf").exists(), "bad arguments leaked PDF")

    # Render from a different directory. The path, template and CSS can contain Unicode.
    folder = cwd / "Café"
    folder.mkdir()
    source = folder / "order.html"
    source.write_text("<p>Café 1042</p>", encoding="utf8")
    plain = run("Café/order.html", "-")
    (folder / "mark.png").write_bytes(pages[0].read_bytes())
    source.write_text('<p>Café 1042</p><img width="96" src="mark.png">', encoding="utf8")
    logo = run("Café/order.html", "-")
    require(b"/Image" in logo and logo != plain, "relative image")
    run("Café/order.html", "--preview", "inferred")
    require((folder / "order.pdf").read_bytes() == logo, "one-file relative image")
    (cwd / "-receipt").write_bytes(order)
    run("--from", "html", "--", "-receipt")
    require((cwd / "-receipt.pdf").read_bytes() == run("-", "-", stdin=order), "explicit format")
    run("Café/order.html", "logo.pdf", "--preview", "logo")
    require((cwd / "inferred/page-1.png").read_bytes() == (cwd / "logo/page-1.png").read_bytes(),
            "one-file preview")
    require((cwd / "logo.pdf").read_bytes() == logo, "relative output")
    run("-", "-", "--font", "does-not-exist.ttf", stdin=order, status=1)

    (cwd / "broken.ttf").write_bytes(b"not a font")
    run("-", "-", "--font", "broken.ttf", stdin=order, status=1)
    symbols = "<p>◇ ♜ ♟</p>".encode()
    run("-", "-", stdin=symbols, status=1)
    font = ROOT.parents[1] / "python/fullbleed_assets/fonts/NotoSansSymbols2-Regular.ttf"
    (cwd / "symbols.ttf").write_bytes(font.read_bytes())
    card = run("-", "-", "--font", "symbols.ttf", stdin=symbols)
    require(card.startswith(b"%PDF-"), "font fallback")
    run("-", "-", "--font", "symbols.ttf", "--font", "symbols.ttf", stdin=symbols, status=1)

    ride = (ROOT / "examples/ride-card.html").read_bytes()
    (cwd / "ride-card.html").write_bytes(ride)
    run("ride-card.html", "--max-pages", "1", "--preview", "ride-pages", "--dpi", "144")
    itinerary = (cwd / "ride-card.pdf").read_bytes()
    proof = (cwd / "ride-pages/page-1.png").read_bytes()
    require(run("-", "-", stdin=ride) == itinerary, "itinerary changed in the pipeline")
    # This auto-height column must size its 0% basis to content. Checking
    # extracted text alone misses rows that are present but clipped (#274).
    rule = b".list, .stops { flex: 1; }"
    require(ride.count(rule) == 1, "missing flexible itinerary column")
    control = ride.replace(rule, b".list, .stops { flex: none; }")
    run("-", "control.pdf", "--preview", "control", "--dpi", "144", "--max-pages", "1", stdin=control)
    require(proof == (cwd / "control/page-1.png").read_bytes(), "clipped itinerary rows or moved footer")

    samples.mkdir()
    for name, data in {
        "ride-card.html": ride, "ride-card.pdf": itinerary, "ride-card.png": proof,
        "invoice.pdf": pdf, "invoice.png": png, "invoice.css": css, "invoice.html": html,
        "two.pdf": (cwd / "two.pdf").read_bytes(), "logo.pdf": logo,
        "logo.png": (cwd / "logo/page-1.png").read_bytes(), "symbols.pdf": card,
        "page-1.png": pages[0].read_bytes(), "page-2.png": pages[1].read_bytes(),
    }.items():
        (samples / name).write_bytes(data)
    reader = None
    if pandoc:
        import documents
        reader = documents.verify(run, cwd, samples, pandoc.resolve(strict=True))
    return checks, reader


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--pandoc", type=Path, help="Also verify Markdown, DOCX and ODT conversions")
    args = parser.parse_args()
    label = TARGETS[args.target]
    args.output.mkdir(parents=True)
    path, program, example = archive(args.binary, args.output, label)
    samples = args.output / "samples"
    with TemporaryDirectory(prefix="print test ") as tmp:
        cwd = Path(tmp)
        exe = cwd / PROGRAM
        exe.write_bytes(program)
        exe.chmod(0o755)
        checks, reader = verify(exe, cwd, samples, args.pandoc, example)
    report = {
        "name": NAME, "version": VERSION, "engine": ENGINE, "target": args.target,
        "runner": platform.machine(), "pandoc": reader, "archive": path.name, "sha256": digest(path.read_bytes()),
        "executable": digest(program), "cases": checks,
        "samples": {f.name: digest(f.read_bytes()) for f in sorted(samples.iterdir())},
    }
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")
    print(f"Verified {path.name} in {len(checks)} calls")


if __name__ == "__main__":
    main()
