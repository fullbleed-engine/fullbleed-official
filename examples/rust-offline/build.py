#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Build the Rust invoice ZIP from the CLI source and its locked dependencies."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
CLI = HERE.parents[1] / "packages/fullbleed-print"
CONFIG = b"""[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
"""


def digest(data):
    return sha256(data).hexdigest()


def files(folder):
    for path in sorted(folder.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink {path}")
        if path.is_file():
            yield path.relative_to(folder).as_posix(), path.read_bytes()


def collect(vendor):
    manifest = tomllib.loads((CLI / "Cargo.toml").read_text("utf8"))
    package = manifest["package"]
    lock = tomllib.loads((CLI / "Cargo.lock").read_text("utf8"))
    locked = {f"{p['name']}-{p['version']}": p["checksum"]
              for p in lock["package"] if "source" in p}
    if set(locked) != {p.name for p in vendor.iterdir()}:
        raise ValueError("The vendor directory does not match Cargo.lock")

    payload = {name: (CLI / name).read_bytes() for name in (
        "Cargo.toml", "Cargo.lock", "LICENSE", "README.md", "THIRD_PARTY_LICENSES.md",
    )}
    for folder in ["assets", "src", "tests", "examples"]:
        for name, content in files(CLI / folder):
            payload[f"{folder}/{name}"] = content
    payload["examples/invoice.rs"] = (HERE / "invoice.rs").read_bytes()
    payload["START-HERE.md"] = (HERE / "START-HERE.md").read_bytes()
    payload[".cargo/config.toml"] = CONFIG

    for name, checksum in locked.items():
        tree = dict(files(vendor / name))
        record = json.loads(tree[".cargo-checksum.json"])
        actual = {k: digest(v) for k, v in tree.items() if k != ".cargo-checksum.json"}
        if record["package"] != checksum or record["files"] != actual:
            raise ValueError(f"Checksum mismatch for {name}")
        for file, data in tree.items():
            payload[f"vendor/{name}/{file}"] = data
    return f"{package['name']}-{package['version']}-rust", payload


def build(out):
    with TemporaryDirectory() as temp:
        vendor = Path(temp) / "vendor"
        subprocess.run(["cargo", "vendor", "--locked", "--versioned-dirs", vendor],
                       check=True, cwd=CLI, stdout=subprocess.DEVNULL)
        name, payload = collect(vendor)
    out.mkdir(parents=True, exist_ok=True)
    archive = out / f"{name}.zip"
    with ZipFile(archive, "x") as bundle:
        for key, data in sorted(payload.items()):
            info = ZipInfo(f"{name}/{key}")
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            bundle.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=9)
    checksum = digest(archive.read_bytes())
    with (out / (archive.name + ".sha256")).open("x", encoding="ascii", newline="\n") as f:
        f.write(f"{checksum}  {archive.name}\n")
    print(f"{archive} ({len(payload)} files, {archive.stat().st_size} bytes)")
    print(checksum)


if __name__ == "__main__":
    build(Path(sys.argv[1]))
