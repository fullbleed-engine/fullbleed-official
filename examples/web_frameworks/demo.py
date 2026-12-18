# SPDX-License-Identifier: MIT
"""Fixed local-demo assets shared by the three framework adapters."""
from importlib.metadata import version
from pathlib import Path

STATIC = Path(__file__).resolve().parent / "static"
DEMO_HEADERS = {"Cache-Control": "no-store"}


def page_html() -> str:
    return (STATIC / "index.html").read_text(encoding="utf-8")


def preview_path() -> Path:
    # The public Docker example still renders with the pinned release. Its
    # saved sample must remain independent of changes to the engine in CI.
    name = "invoice.png" if version("fullbleed") == "2.5.11" else "invoice-source.png"
    return STATIC / name


def preview_bytes() -> bytes:
    return preview_path().read_bytes()
