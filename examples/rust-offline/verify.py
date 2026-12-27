#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Exercise the download with no pre-existing Cargo home or build artifacts."""
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def extract(zip_path, dest):
    checksum, filename = Path(str(zip_path) + ".sha256").read_text("ascii").split()
    require(filename == zip_path.name and checksum == digest(zip_path), "Incorrect ZIP checksum")
    root = dest / zip_path.stem
    with ZipFile(zip_path) as bundle:
        names = bundle.namelist()
        require(len(set(names)) == len(names), "Duplicate file name")
        for key in names:
            path = (dest / key).resolve()
            require("\\" not in key and ".." not in Path(key).parts and path.is_relative_to(root),
                    f"Unexpected archive path {key}")
        bundle.extractall(dest)
    return root


def invoice(folder):
    pdf = folder / "invoice.pdf"
    png = folder / "invoice.png"
    require(pdf.read_bytes().startswith(b"%PDF-"), "Missing PDF header")
    require(png.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"), "Missing PNG header")
    return {"pdf": digest(pdf), "png": digest(png)}


def check(project, temp, out, checksum):
    cargo = temp / "cargo"
    target = temp / "target"
    install = temp / "install"
    for folder in (cargo, target, install):
        folder.mkdir()
    env = {**os.environ, "CARGO_HOME": str(cargo), "CARGO_TARGET_DIR": str(target),
           "CARGO_INSTALL_ROOT": str(install), "CARGO_NET_OFFLINE": "true"}
    commands = []

    def run(*args, reject=False):
        print("+", *args, flush=True)
        result = subprocess.run(args, cwd=project, env=env, timeout=1200, capture_output=True)
        text = (result.stdout + result.stderr).decode("utf8", "replace")
        require((result.returncode != 0) == reject, text)
        commands.append({"args": list(args), "status": result.returncode})
        return text

    out.mkdir(parents=True)
    rustc = run("rustc", "--version").strip()
    example = ["cargo", "run", "--frozen", "--example", "invoice"]
    run(*example)
    original = invoice(project / "northstar")
    require("Choose a new output folder" in run(*example, reject=True), "Overwrite guard")
    require(original == invoice(project / "northstar"), "Original changed on refusal")
    run("cargo", "run", "--frozen", "--", "examples/ride-card.html", "ride.pdf",
        "--preview", "ride-pages")
    require((project / "ride.pdf").read_bytes().startswith(b"%PDF-"), "No itinerary")
    require((project / "ride-pages/page-1.png").is_file(), "Missing itinerary preview")
    run("cargo", "test", "--frozen")
    run("cargo", "install", "--frozen", "--path", ".")
    cli = install / "bin" / ("fullbleed-print.exe" if os.name == "nt" else "fullbleed-print")
    version = run(str(cli), "--version").strip()
    run(str(cli), "demo", "CLI example")
    installed = {
        "pdf": digest(project / "CLI example/invoice.pdf"),
        "png": digest(project / "CLI example/preview/page-1.png"),
    }
    require(installed == original, "The library and installed command disagree")
    for filename, before, after in (
        ("invoice.html", "Maple &amp; Finch", "Pine &amp; Finch"),
        ("invoice.css", "#f8f5ec", "#ffffff"),
    ):
        path = project / "assets" / filename
        data = path.read_bytes()
        require(before.encode() in data, f"No {before} in {filename}")
        path.write_bytes(data.replace(before.encode(), after.encode()))
    run(*example, "--", "revised")
    revised = invoice(project / "revised")
    require(all(revised[k] != original[k] for k in original), "Edits did not change both files")
    require(invoice(project / "northstar") == original, "Lost the original invoice")
    require(not list(cargo.rglob("*.crate")), "Unexpected registry download")
    for folder in ("northstar", "revised"):
        for ext in ("pdf", "png"):
            (out / f"{folder}.{ext}").write_bytes((project / folder / f"invoice.{ext}").read_bytes())
    record = dict(zip_sha256=checksum, os=platform.system(), machine=platform.machine(),
                  rust=rustc, command=version, original=original, revised=revised,
                  itinerary=digest(project / "ride.pdf"), commands=commands)
    (out / "verification.json").write_text(json.dumps(record, indent=2) + "\n", "utf8")
    print(json.dumps(record, indent=2))


def main(folder, out):
    archive, = folder.glob("*.zip")
    with TemporaryDirectory() as tmp:
        temp = Path(tmp).resolve()
        project = extract(archive, temp / "rust project")
        check(project, temp, out, digest(archive))


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
