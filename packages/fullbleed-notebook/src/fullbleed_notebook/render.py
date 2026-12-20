# SPDX-License-Identifier: MIT
"""Turn notebook v4 cells into print markup. Only generated HTML reaches the engine."""

from __future__ import annotations

import re
import warnings
from dataclasses import dataclass
from html import escape
from importlib.resources import files

from markdown_it import MarkdownIt

from .assets import ExportError, ExportWarning, Pictures
from .tables import dataframe_table

# Strip the CSI colors and OSC hyperlinks from terminal output, preserving labels.
_ANSI = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))")
_IMAGES = ("image/png", "image/jpeg")


@dataclass(frozen=True)
class Options:
    """Print options shared by the command, Python API and Jupyter exporter."""

    paper: str = "A4"
    no_input: bool = False
    no_output: bool = False
    no_prompt: bool = False
    math: bool = False
    strict: bool = False


def _text(value):
    if isinstance(value, list) and all(isinstance(part, str) for part in value):
        return "".join(value)
    if not isinstance(value, str):
        raise ExportError("Expected a string or list of strings in this cell.")
    return value


def _pre(text, kind):
    clean = _ANSI.sub("", text).replace("\r\n", "\n").replace("\r", "\n")
    return f'<pre class="{kind}">{escape(clean.rstrip(chr(10)))}</pre>'


class _Document:
    def __init__(self, options):
        self.options = options
        self.cell = 0
        self.pictures = Pictures()
        self.md = MarkdownIt("commonmark", {"html": False}).enable(["table", "strikethrough"])
        # Links keep the visible label. Images must be in the notebook.
        self.md.renderer.rules["link_open"] = self.md.renderer.rules["link_close"] = lambda *_: ""
        self.md.renderer.rules["image"] = self._image
        if options.math:
            try:
                from matplotlib import mathtext  # noqa: F401
                from mdit_py_plugins.dollarmath import dollarmath_plugin
            except ImportError as exc:
                raise ExportError(
                    "Install fullbleed-notebook with the math extra to use MathText."
                ) from exc
            self.md.use(dollarmath_plugin, allow_labels=False, renderer=self._formula)

    def warn(self, message):
        prefix = f"Cell {self.cell}: " if self.cell else ""
        if self.options.strict:
            raise ExportError(prefix + message)
        warnings.warn(prefix + message, ExportWarning, stacklevel=3)

    def _formula(self, expression, options):
        try:
            return self.pictures.formula(expression, options["display_mode"])
        except ExportError:
            raise
        except (ValueError, RuntimeError, OverflowError, RecursionError):
            self.warn("Unsupported math expression. Printing the source.")
            return "<code>" + escape(expression) + "</code>"

    def _image(self, tokens, idx, options, env):
        from urllib.parse import unquote

        token = tokens[idx]
        src = token.attrGet("src") or ""
        if src.startswith("attachment:"):
            entry = env.get("attachments", {}).get(unquote(src[11:]), {})
            if isinstance(entry, dict):
                for mime in _IMAGES:
                    if mime in entry:
                        return self.pictures.picture(_text(entry[mime]), mime)
        for mime in _IMAGES:
            prefix = "data:" + mime + ";base64,"
            if src.startswith(prefix):
                return self.pictures.picture(src[len(prefix) :], mime)
        self.warn("Image is not an embedded PNG or JPEG. Printing its label.")
        return "<em>[" + escape(token.content or "Image") + "]</em>"

    def _rich(self, data):
        if not isinstance(data, dict):
            raise ExportError("Expected a MIME bundle.")
        for mime in _IMAGES:
            if mime in data:
                return (
                    '<div class="figure">' + self.pictures.picture(_text(data[mime]), mime) + "</div>"
                )
        if "text/html" in data:
            table = dataframe_table(_text(data["text/html"]))
            if table:
                return table
        if "text/markdown" in data:
            return self.md.render(_text(data["text/markdown"]))
        if "text/latex" in data and self.options.math:
            expression = _text(data["text/latex"]).strip()
            if expression.startswith("$") and expression.endswith("$"):
                return self.md.render(expression)
        if "text/plain" in data:
            if len(data) > 1:
                self.warn("Unsupported rich output. Printing its plain text alternative.")
            return _pre(_text(data["text/plain"]), "result")
        self.warn("No printable representation of this output.")
        return '<p class="omitted">[Unsupported output]</p>'

    def _output(self, output):
        if not isinstance(output, dict):
            raise ExportError("Invalid output entry.")
        kind = output.get("output_type")
        if kind in ("display_data", "execute_result"):
            return self._rich(output.get("data"))
        if kind == "stream":
            return _pre(
                _text(output.get("text")), "error" if output.get("name") == "stderr" else "result"
            )
        if kind == "error":
            lines = output.get("traceback")
            if isinstance(lines, list) and lines:
                return _pre("\n".join(_text(line) for line in lines), "error")
            return _pre(
                _text(output.get("ename", "Error")) + ": " + _text(output.get("evalue", "")), "error"
            )
        self.warn("Unknown notebook output.")
        return '<p class="omitted">[Unsupported output]</p>'

    def _cell(self, cell):
        if not isinstance(cell, dict) or not isinstance(cell.get("metadata", {}), dict):
            raise ExportError("Invalid cell.")
        meta = cell.get("metadata", {})
        tags = meta.get("tags", [])
        if not isinstance(tags, list) or not all(isinstance(t, str) for t in tags):
            raise ExportError("Invalid cell tags.")
        if "remove-cell" in tags:
            return ""
        raw = _text(cell.get("source", ""))
        kind = cell.get("cell_type")
        if kind == "markdown":
            attachments = cell.get("attachments", {})
            if not isinstance(attachments, dict):
                raise ExportError("Invalid Markdown attachments.")
            return self.md.render(raw, {"attachments": attachments})
        if kind == "raw":
            return _pre(raw, "raw") if raw.strip() else ""
        if kind != "code":
            raise ExportError("Unsupported cell type.")
        transient = meta.get("transient", {})
        if not isinstance(transient, dict):
            raise ExportError("Invalid transient cell metadata.")
        number = cell.get("execution_count")
        count = str(number) if type(number) is int and number >= 0 else " "
        parts = []
        hidden = self.options.no_input or "remove-input" in tags or transient.get("remove_source")
        if not hidden and raw.strip():
            if not self.options.no_prompt:
                parts.append(f'<div class="prompt">In [{count}]</div>')
            parts.append(_pre(raw, "source"))
        if not self.options.no_output and not {"remove-output", "remove-outputs"}.intersection(tags):
            outputs = cell.get("outputs", [])
            if not isinstance(outputs, list):
                raise ExportError("Expected a list of saved outputs.")
            for output in outputs:
                parts.append(self._output(output))
        return "".join(parts)

    def compose(self, notebook):
        if not isinstance(notebook, dict) or notebook.get("nbformat") != 4:
            raise ExportError("Expected a Jupyter notebook in nbformat 4.")
        cells = notebook.get("cells")
        if not isinstance(cells, list) or len(cells) > 2000:
            raise ExportError("Expected a list of up to 2,000 cells.")
        parts = []
        for self.cell, cell in enumerate(cells, 1):
            try:
                parts.append(self._cell(cell))
            except ExportError as exc:
                if str(exc).startswith("Cell "):
                    raise
                raise ExportError(f"Cell {self.cell}: {exc}") from exc
        self.cell = 0
        body = "\n".join(parts)
        if not body.strip():
            raise ExportError("Nothing to print. Check hidden cells and save any outputs first.")
        return "<!doctype html><html><body>" + body + "</body></html>"


def render_pdf(notebook: dict, options: Options = Options()) -> bytes:
    """Render an in-memory v4 notebook without running its cells or fetching linked content."""
    import fullbleed

    if options.paper not in ("A4", "Letter"):
        raise ExportError("Choose A4 or Letter.")
    doc = _Document(options)
    html = doc.compose(notebook)
    fonts = files("fullbleed_assets").joinpath("fonts")
    font_files = [
        str(fonts.joinpath(name))
        for name in (
            "Inter-Variable.ttf",
            "NotoSans-Regular.ttf",
            "NotoSansMath-Regular.ttf",
            "NotoSansSymbols-Regular.ttf",
            "NotoSansSymbols2-Regular.ttf",
        )
    ]
    css = files(__package__).joinpath("layout.css").read_text(encoding="utf-8")
    engine = fullbleed.PdfEngine(font_files=font_files)
    pdf, missing = engine.render_pdf_with_glyph_report(html, css.replace("PAPER_SIZE", options.paper))
    if missing:
        points = ", ".join(f"U+{item['codepoint']:04X}" for item in missing[:8])
        doc.warn(f"The bundled fonts lack glyphs for {points}. Check the PDF.")
    return pdf
