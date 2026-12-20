# SPDX-License-Identifier: MIT
"""Command-line entry point for saved notebooks."""

import argparse
import json
import os
import sys
import tempfile
from pathlib import Path

from . import ExportError, Options, render_pdf


def _save(output, data, force):
    if not force:
        try:
            with output.open("xb") as stream:
                stream.write(data)
            return
        except FileExistsError as exc:
            raise ExportError(f"{output} already exists. Use --force to replace it.") from exc
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as stream:
        temp = Path(stream.name)
        try:
            stream.write(data)
            stream.close()
            os.replace(temp, output)
        finally:
            stream.close()
            temp.unlink(missing_ok=True)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Print a saved Jupyter notebook without running its cells."
    )
    parser.add_argument("notebook", type=Path, help="path to a .ipynb file")
    parser.add_argument("-o", "--output", type=Path, help="PDF path (default: next to the notebook)")
    parser.add_argument("--paper", choices=["A4", "Letter"], default="A4")
    parser.add_argument("--no-input", action="store_true", help="hide code, keeping saved results")
    parser.add_argument("--no-output", action="store_true", help="hide saved results")
    parser.add_argument("--no-prompt", action="store_true", help="hide execution numbers")
    parser.add_argument(
        "--math", action="store_true", help="draw dollar-delimited math (requires the math extra)"
    )
    parser.add_argument(
        "--strict", action="store_true", help="stop on missing content or glyph warnings"
    )
    parser.add_argument("--force", action="store_true", help="replace an existing PDF")
    args = parser.parse_args(argv)
    output = args.output or args.notebook.with_suffix(".pdf")
    try:
        if args.notebook.suffix.lower() != ".ipynb" or output.suffix.lower() != ".pdf":
            raise ExportError("Choose a .ipynb input and a .pdf output.")
        if output.is_symlink() or (output.exists() and output.samefile(args.notebook)):
            raise ExportError("Choose a separate PDF path without a symlink.")
        limit = 64 * 1024 * 1024
        with args.notebook.open("rb") as stream:
            data = stream.read(limit + 1)
        if len(data) > limit:
            raise ExportError("Split the notebook into files of at most 64 MiB.")
        settings = Options(
            args.paper, args.no_input, args.no_output, args.no_prompt, args.math, args.strict
        )
        _save(output, render_pdf(json.loads(data), settings), args.force)
    except (OSError, ValueError, RuntimeError, RecursionError) as exc:
        print(f"fullbleed-notebook: {exc}", file=sys.stderr)
        return 1
    print(output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
