# SPDX-License-Identifier: MIT
"""Check PyPI storage and recover exact files from a reviewed release manifest."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.error import HTTPError
from urllib.request import urlopen

REPOSITORY = "https://github.com/fullbleed-engine/fullbleed-official"
PROJECT = "https://pypi.org/pypi/fullbleed"
MANIFESTS = Path(__file__).resolve().parents[1] / "docs/release"


def load_json(url: str) -> dict:
    with urlopen(url, timeout=60) as response:
        return json.load(response)


def check_space(releases: dict, pending: int, limit_gib: int, *, enforce: bool) -> None:
    """Estimate usage from the public inventory, including yanked files."""
    used = sum(item["size"] for release in releases.values() for item in release)
    print(f"PyPI lists {used:,} bytes. Pending upload adds {pending:,} bytes.")
    if limit_gib <= 0:
        raise ValueError("Expected a positive project limit in GiB")
    remaining = limit_gib * 2**30 - used - pending
    if remaining < 0:
        message = (
            f"Estimated storage exceeds the configured {limit_gib} GiB project limit "
            f"by {-remaining:,} {'byte' if remaining == -1 else 'bytes'}"
        )
        if enforce:
            raise ValueError(message)
        print(f"Dry run only. {message}.")
    else:
        unit = "byte" if remaining == 1 else "bytes"
        print(f"Estimated space left after upload is {remaining:,} {unit} with a {limit_gib} GiB limit.")


def verify_tag(manifest: dict, tag: str, commit: str) -> None:
    if tag != manifest["tag"] or commit != manifest["commit"]:
        raise ValueError("Tag or commit differs from the reviewed release")
    ref = f"refs/tags/{tag}"
    output = subprocess.check_output(
        ["git", "ls-remote", "--tags", REPOSITORY + ".git", ref, ref + "^{}"],
        text=True, timeout=60,
    )
    refs = {name: digest for digest, name in (line.split() for line in output.splitlines())}
    if refs != {ref: manifest["tag_object"], ref + "^{}": commit}:
        raise ValueError("Remote annotated tag or target changed")


def reviewed_files(manifest: dict, version: str) -> dict:
    """Validate distribution names and hashes before using any download path."""
    expected = manifest["files"]
    if not expected:
        raise ValueError("Empty release manifest")
    for name, entry in expected.items():
        if not re.fullmatch(
            rf"fullbleed-{re.escape(version)}(?:\.tar\.gz|-cp310-abi3-[a-zA-Z0-9_.]+\.whl)",
            name,
        ):
            raise ValueError(f"Unexpected distribution filename {name!r}")
        if not re.fullmatch(r"[0-9a-f]{64}", entry["sha256"]) or entry["size"] <= 0:
            raise ValueError(f"Invalid manifest entry for {name}")
    return expected.copy()


def missing_files(manifest: dict, published: list[dict], version: str) -> dict:
    """Fail closed on inconsistent inventory, even for a previously uploaded file."""
    missing = reviewed_files(manifest, version)
    if not published:
        raise ValueError("Recovery requires an existing partial PyPI release")
    for record in published:
        name = record["filename"]
        if name not in missing:
            raise ValueError(f"Unknown or duplicate distribution on PyPI: {name!r}")
        entry = missing.pop(name)
        if (record["yanked"] or entry["sha256"] != record["digests"]["sha256"]
                or entry["size"] != record["size"]):
            raise ValueError(f"Published file differs from the manifest or is yanked: {name}")
    return missing


def pending_files(manifest: dict, releases: dict, version: str) -> dict:
    """Stage an initial upload only for a reviewed, explicitly opted-in release."""
    try:
        index = load_json(f"{PROJECT}/{version}/json")
    except HTTPError as error:
        if (error.code != 404 or version in releases
                or manifest.get("allow_initial_upload") is not True):
            raise
        return reviewed_files(manifest, version)

    if version not in releases or index["info"]["version"] != version:
        raise ValueError("The two PyPI inventories disagree on the release version.")
    missing = missing_files(manifest, index["urls"], version)
    if missing != missing_files(manifest, releases[version], version):
        raise ValueError("The two PyPI inventories disagree. Retry once the indexes agree.")
    return missing


def stage_files(tag: str, missing: dict, destination: Path) -> None:
    if destination.exists():
        raise FileExistsError(f"Refusing an existing output directory: {destination}")
    with tempfile.TemporaryDirectory(dir=destination.parent) as name:
        staging = Path(name) / "verified"
        staging.mkdir()
        for filename, entry in sorted(missing.items()):
            print(f"Checking {filename}")
            url = f"{REPOSITORY}/releases/download/{tag}/{filename}"
            with urlopen(url, timeout=180) as source:
                data = source.read(entry["size"] + 1)
            if len(data) != entry["size"] or hashlib.sha256(data).hexdigest() != entry["sha256"]:
                raise ValueError(f"GitHub asset differs from the reviewed release: {filename}")
            (staging / filename).write_bytes(data)
        staging.rename(destination)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--limit-gib", type=int, required=True)
    parser.add_argument("--dist", type=Path, help="Check available space for a new release")
    parser.add_argument("--tag")
    parser.add_argument("--commit")
    parser.add_argument("--out", type=Path)
    parser.add_argument(
        "--dry-run", action="store_true",
        help="Report capacity even when the files would exceed the project limit",
    )
    args = parser.parse_args()
    releases = load_json(f"{PROJECT}/json")["releases"]
    if args.dist:
        if args.tag or args.commit or args.out:
            parser.error("Do not combine --dist with recovery arguments")
        pending = sum(f.stat().st_size for f in args.dist.iterdir() if f.is_file())
        if not pending:
            raise ValueError("Empty distribution directory")
        check_space(releases, pending, args.limit_gib, enforce=not args.dry_run)
        return

    if not re.fullmatch(r"v\d+\.\d+\.\d+", args.tag or "") or not args.commit or not args.out:
        parser.error("Recovery needs --tag vX.Y.Z, --commit and --out")
    version = args.tag[1:]
    manifest = json.loads((MANIFESTS / f"{version}-python.json").read_bytes())
    verify_tag(manifest, args.tag, args.commit)
    missing = pending_files(manifest, releases, version)
    if not missing:
        print("All distributions already match. Nothing to upload.")
        return
    check_space(releases, sum(f["size"] for f in missing.values()), args.limit_gib,
                enforce=not args.dry_run)
    stage_files(args.tag, missing, args.out)


if __name__ == "__main__":
    main()
