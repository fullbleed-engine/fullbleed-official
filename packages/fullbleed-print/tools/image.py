#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Build, reload and exercise a Docker archive on a disposable Linux runner."""
import argparse
import gzip
import json
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory

from package import ENGINE, NAME, ROOT, TARGETS, VERSION, digest, require


def prepare(dist, report, context):
    """Only the checked native executable, notices and two examples enter the image."""
    label = TARGETS[report["target"]]
    folder = f"{NAME}-{VERSION}-{label}"
    require(report["name"] == NAME and report["version"] == VERSION and report["engine"] == ENGINE,
            "Unexpected native version")
    require(label.startswith("linux-") and report["archive"] == folder + ".tar.gz", "Linux archive required")
    archive = dist / report["archive"]
    require(digest(archive.read_bytes()) == report["sha256"], "Archive digest mismatch")
    with tarfile.open(archive, "r:gz") as src:
        for name in (NAME, "LICENSE", "THIRD_PARTY_LICENSES.md", "northstar.html"):
            item = src.getmember(f"{folder}/{name}")
            require(item.isfile() and 0 < item.size < 64_000_000, "Unexpected member")
            data = src.extractfile(item).read()
            if name == NAME:
                require(digest(data) == report["executable"], "Executable digest mismatch")
            (context / name).write_bytes(data)
    ride = (dist / "samples/ride-card.html").read_bytes()
    require(digest(ride) == report["samples"]["ride-card.html"], "Itinerary digest mismatch")
    (context / "ride-card.html").write_bytes(ride)
    shutil.copyfile(ROOT / "Dockerfile", context / "Dockerfile")


def docker(*args, stdin=b"", status=0):
    result = subprocess.run(["docker", *args], input=stdin, capture_output=True, timeout=180)
    require(result.returncode == status, (args, result.returncode, result.stderr[-2000:]))
    if status:
        require(result.stderr and not result.stdout, "Failed export wrote to stdout")
    return result.stdout


def build(dist, report, archive, tag):
    with TemporaryDirectory() as work:
        context = Path(work) / "image"
        context.mkdir()
        prepare(dist, report, context)
        raw = Path(work) / "docker.tar"
        # The default Docker driver on Actions cannot export directly to a tar.
        # Refuse to replace any pre-existing local tag.
        require(not docker("image", "ls", "-q", tag).strip(), f"Tag already exists locally: {tag}")
        iid = Path(work) / "id"
        docker("build", "--network=none", "--provenance=false", "--iidfile", str(iid),
               "--label", f"org.opencontainers.image.version={VERSION}", "--tag", tag, str(context))
        original, = json.loads(docker("image", "inspect", tag))
        require(original["Id"] == iid.read_text().strip(), "Image ID after build")
        docker("image", "save", "--output", str(raw), tag)
        require(docker("image", "inspect", "--format", "{{.Id}}", tag).decode().strip() == original["Id"],
                "Tag changed before reload")
        docker("image", "rm", tag)
        with archive.open("xb") as file, gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as out:
            with raw.open("rb") as src:
                shutil.copyfileobj(src, out)
        return original["Id"]


def check(report, archive, tag, ride):
    arch = {"linux-arm64": "arm64", "linux-x86_64": "amd64"}[TARGETS[report["target"]]]
    host = {"aarch64": "arm64", "x86_64": "amd64"}[platform.machine()]
    require(arch == host, "Run on the native platform")
    require(not docker("image", "ls", "-q", tag).strip(), f"Tag already exists locally: {tag}")
    docker("image", "load", "--input", str(archive))
    info, = json.loads(docker("image", "inspect", tag))
    cfg = info["Config"]
    require(info["Architecture"] == arch and info["Os"] == "linux", "Platform mismatch")
    require(cfg["User"] == "10001:10001" and cfg["Entrypoint"] == ["/fullbleed-print"]
            and cfg["Cmd"] == ["-", "-"], "Unexpected defaults")
    require(cfg["Labels"]["org.opencontainers.image.version"] == VERSION, "Version label")
    args = ["run", "--rm", "--pull=never", "-i", "--network=none", "--read-only",
            "--cap-drop=ALL", "--security-opt=no-new-privileges:true", tag]
    version = docker(*args, "--version").decode().strip()
    require(version == f"{NAME} {VERSION} (Fullbleed {ENGINE})", version)
    invoice = docker(*args, "/examples/northstar.html", "-")
    require(digest(invoice) == report["samples"]["invoice.pdf"], "Invoice differs from native command")
    pdf = docker(*args, stdin=ride)
    require(pdf == docker(*args, "/examples/ride-card.html", "-")
            and digest(pdf) == report["samples"]["ride-card.pdf"], "Itinerary differs from native command")
    docker(*args, "-", "-", "--max-pages", "1",
           stdin=b'<div style="break-after:page">One</div><div>Two</div>', status=1)
    docker(*args, stdin=b"", status=1)
    return {"tag": tag, "platform": f"linux/{arch}", "id": info["Id"], "user": cfg["User"],
            "archive": archive.name, "sha256": digest(archive.read_bytes()), "bytes": archive.stat().st_size,
            "invoice": digest(invoice), "itinerary": digest(pdf)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path, help="Output of tools/package.py")
    args = parser.parse_args()
    dist = args.dist.resolve(strict=True)
    report = json.loads((dist / "report.json").read_bytes())
    arch = TARGETS[report["target"]].removeprefix("linux-")
    tag = f"{NAME}:{VERSION}"
    archive = dist / f"{NAME}-{VERSION}-docker-{arch}.tar.gz"
    built_id = build(dist, report, archive, tag)
    result = check(report, archive, tag, (dist / "samples/ride-card.html").read_bytes())
    require(result["id"] == built_id, "Image ID changed when reloaded")
    (dist / "image.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
