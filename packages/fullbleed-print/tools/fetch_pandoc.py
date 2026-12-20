#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Fetch a pinned, checksum-verified Pandoc executable for the CI reader tests."""

from hashlib import sha256
from io import BytesIO
from pathlib import Path
import sys
import tarfile
from urllib.request import urlopen
from zipfile import ZipFile

VERSION = "3.15"
ARCHIVES = {
    "pandoc-3.15-arm64-macOS.zip": "71b87dae3a842e217588afcc2a263562eed7e97c262b15793721d7a687f17903",
    "pandoc-3.15-linux-amd64.tar.gz": "b1b952cf00581713d9141f571b1855bc40fc766061ea97e51bba6f48efa0ddac",
    "pandoc-3.15-linux-arm64.tar.gz": "715e5137b7594c243c4f5462ebae6d62d9d3f5bfa826f4ae833ade5e40a07052",
    "pandoc-3.15-windows-x86_64.zip": "e2a4ef90759932b574f4e4afcf624b7f8b9b14cbba8744e86266a9096d351247",
    "pandoc-3.15-x86_64-macOS.zip": "90e0c66d00fb4dd2333c11d26498f57093548a68e58a1d0f5ffe874dd8624ca8",
}


def main(target, destination):
    from package import TARGETS
    platform, cpu = TARGETS[target].split("-")
    if platform == "windows":
        # The upstream Windows release is x64. Windows 11 on Arm runs that
        # reader under emulation. The Fullbleed binary itself is native.
        suffix = "windows-x86_64.zip"
    elif platform == "linux":
        suffix = f"linux-{'amd64' if cpu == 'x86_64' else 'arm64'}.tar.gz"
    else:
        suffix = f"{cpu}-macOS.zip"
    filename = f"pandoc-{VERSION}-{suffix}"
    expected = ARCHIVES[filename]
    url = f"https://github.com/jgm/pandoc/releases/download/{VERSION}/{filename}"
    with urlopen(url, timeout=150) as response:
        data = response.read()
    if sha256(data).hexdigest() != expected:
        raise ValueError(f"Checksum mismatch for {filename}")
    program = "pandoc.exe" if platform == "windows" else "pandoc"
    if filename.endswith(".zip"):
        with ZipFile(BytesIO(data)) as archive:
            [binary] = [archive.read(n) for n in archive.namelist() if n.endswith("/" + program)]
    else:
        with tarfile.open(fileobj=BytesIO(data), mode="r:gz") as archive:
            [member] = [m for m in archive if m.isfile() and m.name.endswith("/bin/pandoc")]
            binary = archive.extractfile(member).read()
    out = Path(destination) / program
    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("xb") as file:
        file.write(binary)
    out.chmod(0o755)
    print(f"Verified {filename} ({expected})")


if __name__ == "__main__":
    main(*sys.argv[1:])
