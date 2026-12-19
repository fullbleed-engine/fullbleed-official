# SPDX-License-Identifier: MIT
"""Run the package quickstarts as a reader with an installed wheel and Cargo."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from pypdf import PdfReader

ROOT = Path(__file__).resolve().parents[1]


def examples(language: str) -> list[str]:
    text = (ROOT / "docs/registry" / f"{language}.md").read_text(encoding="utf-8")
    return re.findall(rf"^```{language}\n(.*?)\n```$", text, re.MULTILINE | re.DOTALL)


def check_receipt(folder: Path) -> bytes:
    data = folder / "receipt.pdf"
    reader = PdfReader(data)
    (page,) = reader.pages
    if (page.mediabox.width, page.mediabox.height) != (288, 216):
        raise ValueError(f"{folder.name} did not produce a 4 by 3 inch page")
    if "".join(page.extract_text().split()) != "NORTHSTARSTUDIOReceipt10423archivalprintsUSD48.00":
        raise ValueError(f"{folder.name} lost or duplicated receipt content")
    return data.read_bytes()


def run_python(folder: Path, code: str) -> bytes:
    folder.mkdir()
    (folder / "receipt.py").write_text(code + "\n", encoding="utf-8")
    subprocess.run([sys.executable, "-I", "receipt.py"], cwd=folder, check=True)
    return check_receipt(folder)


def run_rust(folder: Path) -> bytes:
    (code,) = examples("rust")
    (folder / "src").mkdir(parents=True)
    (folder / "src/main.rs").write_text(code + "\n", encoding="utf-8")
    # Reuse the dependencies already resolved for the wheel. Only the consumer
    # package itself is new to the lockfile.
    shutil.copyfile(ROOT / "Cargo.lock", folder / "Cargo.lock")
    (folder / "Cargo.toml").write_text(
        '[package]\nname = "receipt"\nversion = "0.0.0"\nedition = "2024"\n'
        '[dependencies]\nfullbleed = { path = ' + json.dumps(ROOT.as_posix()) + ' }\n',
        encoding="utf-8",
    )
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))
    subprocess.run(["cargo", "run", "--offline"], cwd=folder, env=env, check=True)
    return check_receipt(folder)


def main() -> None:
    html, component = examples("python")
    # The second example replaces the last two lines of the first one.
    prefix = html.rsplit("\n", 2)[0]
    with tempfile.TemporaryDirectory(prefix="fullbleed receipt ") as name:
        root = Path(name)
        original = run_python(root / "html", html)
        composed = run_python(root / "component", prefix + "\n" + component)
        native = run_rust(root / "rust")
        if original != composed or original != native:
            raise ValueError("The three examples produced different PDFs")
        print(f"All three examples produced the same {len(original)}-byte receipt.")


if __name__ == "__main__":
    main()
