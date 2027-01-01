# SPDX-License-Identifier: MIT
"""Render each PDF in a fresh Python process, using only supplied image assets.

Use a virtual environment with Fullbleed installed. The child runs in Python's
isolated mode and loads the installed engine. A timeout stops the child. Process
separation does not sandbox HTML, enforce a memory ceiling or sanitize the PDF.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import threading
from collections.abc import Mapping
from pathlib import Path

__all__ = ["RenderError", "Renderer", "render_pdf"]

_MIB = 1024 * 1024
_FILE = Path(__file__).resolve()
_KINDS = {
    "svg": "svg", "png": "image", "jpg": "image", "jpeg": "image",
    "ttf": "font", "otf": "font",
}
_MESSAGES = {
    "BUSY": "All render slots are in use.",
    "INPUT_TOO_LARGE": "The request exceeds the input byte limit.",
    "OUTPUT_TOO_LARGE": "The PDF exceeds the output byte limit.",
    "ASSET_FILESYSTEM_BLOCKED": "Supply the image as named bytes or a data URI.",
    "TIMEOUT": "The render worker exceeded its time limit.",
    "WORKER_UNAVAILABLE": "Use a virtual environment with a compatible Fullbleed wheel installed.",
    "WORKER_FAILED": "The worker exited without a complete PDF.",
    "RENDER_FAILED": "Fullbleed could not render the document.",
}


class RenderError(RuntimeError):
    """A stable error code without the document, worker logs or file paths."""

    def __init__(self, code: str):
        self.code = code
        super().__init__(_MESSAGES[code])


def _request(html, css, assets, limit, output_limit):
    # Count the original bytes. Send them unchanged after a small JSON header.
    chunks = []
    for text in (html, css):
        if not isinstance(text, str):
            raise TypeError("HTML and CSS must be strings.")
        if len(text) > limit:
            raise RenderError("INPUT_TOO_LARGE")
        encoded = text.encode("utf-8")
        limit -= len(encoded)
        if limit < 0:
            raise RenderError("INPUT_TOO_LARGE")
        chunks.append(encoded)

    names = []
    seen = set()
    if assets is not None:
        if not isinstance(assets, Mapping):
            raise TypeError("assets must map filenames to bytes.")
        for name, data in assets.items():
            if len(names) >= 128:
                raise ValueError("Supply at most 128 assets.")
            if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,127}", name):
                raise ValueError("Use simple ASCII filenames without directories.")
            kind = _KINDS.get(name.rpartition(".")[2].lower()) if "." in name else None
            if kind is None or name.lower() in seen:
                raise ValueError("Use unique PNG, JPEG, SVG, TTF or OTF filenames.")
            if not isinstance(data, bytes):
                raise TypeError("Supply each asset as bytes.")
            limit -= len(name) + len(data)
            if limit < 0:
                raise RenderError("INPUT_TOO_LARGE")
            seen.add(name.lower())
            names.append((name, kind, len(data)))
            chunks.append(data)
    header = [output_limit, len(chunks[0]), len(chunks[1]), names]
    return b"".join([json.dumps(header).encode("ascii"), b"\n", *chunks])


def _command():
    # Match CPython's multiprocessing launcher on Windows. Killing the venv
    # redirector alone would leave its interpreter and our pipes alive.
    exe = sys.executable
    if not exe:
        raise RenderError("WORKER_UNAVAILABLE")
    inherited = ("SYSTEMROOT", "WINDIR", "TEMP", "TMP", "TMPDIR")
    env = {key: os.environ[key] for key in inherited if key in os.environ}
    if sys.platform == "win32" and exe != getattr(sys, "_base_executable", exe):
        env["__PYVENV_LAUNCHER__"] = exe
        exe = sys._base_executable
    return [exe, "-I", "-B", str(_FILE), "--worker"], env


def _invoke(data: bytes, timeout: float) -> bytes:
    args, env = _command()
    # Windows can block in the stdin write before communicate checks a timeout.
    # Start the watchdog before writing anything. Always reap the direct child.
    try:
        child = subprocess.Popen(
            args, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except OSError:
        raise RenderError("WORKER_UNAVAILABLE") from None

    expired = threading.Event()

    def stop():
        if child.poll() is None:
            expired.set()
            child.kill()

    timer = threading.Timer(timeout, stop)
    with child:
        try:
            timer.start()
            result, _ = child.communicate(data)
        except BaseException:
            child.kill()
            raise
        finally:
            timer.cancel()
            if timer.ident is not None:
                timer.join()
    if expired.is_set():
        raise RenderError("TIMEOUT")
    if child.returncode:
        raise RenderError("WORKER_FAILED")
    return result


class Renderer:
    """Bound simultaneous calls per instance. There is no background pool.

    Limits are per document. Input includes UTF-8 HTML and CSS, asset names
    and asset bytes. The child checks the PDF size after rendering, before
    it returns any bytes. Each in-flight call occupies one slot until exit.
    """

    def __init__(
        self, *, max_workers: int = 4, max_input_bytes: int = 8 * _MIB,
        max_output_bytes: int = 16 * _MIB,
    ):
        for value in (max_workers, max_input_bytes, max_output_bytes):
            if type(value) is not int or value < 1:
                raise ValueError("Worker and byte limits must be positive integers.")
        self._slots = threading.BoundedSemaphore(max_workers)
        self._input_limit = max_input_bytes
        self._output_limit = max_output_bytes

    def render_pdf(
        self, html: str, css: str = "", *,
        assets: Mapping[str, bytes] | None = None, timeout: float = 10.0,
    ) -> bytes:
        """Return a complete PDF or raise RenderError. Timeout is in seconds.

        Supply named PNG, JPEG, SVG, TTF or OTF bytes. The worker uses the
        bundled-assets method on every call, including calls without assets.
        """
        if type(timeout) not in (float, int) or not 0 < timeout <= threading.TIMEOUT_MAX:
            raise ValueError("timeout must be a positive, finite number of seconds.")
        if not self._slots.acquire(blocking=False):
            raise RenderError("BUSY")
        try:
            data = _request(html, css, assets, self._input_limit, self._output_limit)
            result = _invoke(data, timeout)
            if result.startswith(b"!"):
                code = result[1:].decode("ascii", "replace")
                raise RenderError(code if code in _MESSAGES else "WORKER_FAILED")
            if len(result) > self._output_limit:
                raise RenderError("OUTPUT_TOO_LARGE")
            if not result.startswith(b"%PDF-") or not result.rstrip().endswith(b"%%EOF"):
                raise RenderError("WORKER_FAILED")
            return result
        finally:
            self._slots.release()


def _worker(stream):
    try:
        from fullbleed import AssetBundle, PdfEngine
    except (ImportError, OSError):
        return b"!WORKER_UNAVAILABLE"
    if not hasattr(PdfEngine, "render_pdf_bundled_assets"):
        return b"!WORKER_UNAVAILABLE"

    def read_chunk(size):
        data = stream.read(size)
        if len(data) != size:
            raise EOFError("Incomplete render request.")
        return data

    limit, html_size, css_size, assets = json.loads(stream.readline())
    html = read_chunk(html_size).decode("utf-8")
    css = read_chunk(css_size).decode("utf-8")
    try:
        engine = PdfEngine()
        if assets:
            bundle = AssetBundle()
            for name, kind, size in assets:
                bundle.add_bytes(name, read_chunk(size), kind)
            engine.register_bundle(bundle)
        pdf = engine.render_pdf_bundled_assets(html, css)
    except Exception as exc:
        if "ASSET_FILESYSTEM_BLOCKED" in str(exc):
            return b"!ASSET_FILESYSTEM_BLOCKED"
        return b"!RENDER_FAILED"
    return pdf if len(pdf) <= limit else b"!OUTPUT_TOO_LARGE"


# The convenience function shares four slots per importing process.
render_pdf = Renderer().render_pdf


if __name__ == "__main__":
    if sys.argv[1:] != ["--worker"]:
        raise SystemExit("Import render_pdf from this module to start a render.")
    sys.stdout.buffer.write(_worker(sys.stdin.buffer))
