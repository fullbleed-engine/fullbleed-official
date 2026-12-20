# /// script
# requires-python = ">=3.10"
# dependencies = ["fullbleed==2.5.55"]
# ///
# SPDX-License-Identifier: MIT
"""Migrate trusted, static wkhtmltopdf inputs. Run with --help or --print-css."""

from __future__ import annotations

import argparse
from collections.abc import Mapping
from html.parser import HTMLParser
from importlib.resources import files
from pathlib import Path
import re
import sys


_SIZES = {"a3": "A3", "a4": "A4", "a5": "A5", "letter": "Letter", "legal": "Legal"}
_MARGINS = ("margin-top", "margin-right", "margin-bottom", "margin-left")
_BANDS = {
    f"{name}-{side}": f"@{edge}-{side}"
    for name, edge in (("header", "top"), ("footer", "bottom"))
    for side in ("left", "center", "right")
}
_FLAGS = ("quiet", "disable-javascript", "print-media-type")
_VALUES = ("page-size", "orientation", "encoding", *_MARGINS, *_BANDS)
_SHORT = {
    "page-size": "s",
    "orientation": "O",
    "quiet": "q",
    **{k: k[7].upper() for k in _MARGINS},
}


def _length(value) -> str:
    match = re.fullmatch(
        r"([0-9]+(?:\.[0-9]+)?|\.[0-9]+)\s*(mm|cm|in|pt|px)?",
        str(value).strip().lower(),
    )
    if not match:
        raise ValueError("use a nonnegative margin in mm, cm, in, pt or px")
    return match[1] + (match[2] or "mm")


def _content(label: str) -> str:
    if not isinstance(label, str) or not label.isprintable():
        raise ValueError("headers and footers need one line of printable text")
    counters = {"[page]": "counter(page)", "[topage]": "counter(pages)"}
    parts = []
    for part in re.split(r"(\[[a-zA-Z][\w-]*\])", label):
        if part in counters:
            parts.append(counters[part])
        elif re.fullmatch(r"\[[a-zA-Z][\w-]*\]", part):
            raise ValueError("only [page] and [topage] are supported in page labels")
        elif part:
            escaped = part.replace("\\", "\\\\").replace('"', '\\"')
            parts.append(f'"{escaped}"')
    return " ".join(parts) or '""'


def page_css(options=None) -> str:
    """Translate a subset of wkhtmltopdf options using only the standard library."""
    if options is None:
        options = {}
    if not isinstance(options, Mapping):
        raise TypeError("options must be a mapping")
    opts = {}
    for raw, value in options.items():
        if not isinstance(raw, str):
            raise TypeError("option names must be strings")
        key = raw.removeprefix("--")
        if key not in _VALUES + _FLAGS:
            raise ValueError(f"unsupported wkhtmltopdf option: {key}")
        if key in opts:
            raise ValueError(f"duplicate option: {key}")
        if key in _FLAGS and value not in (None, "", True):
            raise ValueError(f"{key} takes no value")
        opts[key] = value

    if str(opts.get("encoding", "utf-8")).lower() not in ("utf8", "utf-8"):
        raise ValueError("convert inputs to UTF-8 first")
    size = _SIZES.get(str(opts.get("page-size", "A4")).lower())
    if not size:
        raise ValueError("choose A3, A4, A5, Letter or Legal")
    orientation = str(opts.get("orientation", "Portrait")).lower()
    if orientation not in ("portrait", "landscape"):
        raise ValueError("choose Portrait or Landscape")
    margins = " ".join(_length(opts.get(edge, "10mm")) for edge in _MARGINS)
    rules = ["@page {", f"  size: {size} {orientation};", f"  margin: {margins};"]
    for key, box in _BANDS.items():
        if key in opts:
            rules.append(
                f"  {box} {{ content: {_content(opts[key])}; font-size: 10pt; }}"
            )
    return "\n".join([*rules, "}", ""])


def _local(value) -> Path:
    if not isinstance(value, (str, Path)):
        raise TypeError("expected one local path")
    path = str(value)
    scheme = re.match(r"^[a-zA-Z][\w+.-]+:", path)
    if path.startswith(("//", "\\\\")) or (scheme and not Path(path).drive):
        raise ValueError("use a local path instead of a URL")
    return Path(path)


class _Template(HTMLParser):
    """Catch common migration mistakes. This is not an HTML sanitizer."""

    def __init__(self):
        super().__init__()
        self.images = set()

    def handle_starttag(self, tag, attrs):
        attr = dict(attrs)
        if tag == "meta" and (attr.get("name") or "").lower().startswith("pdfkit-"):
            raise ValueError("move pdfkit-* meta settings into options")
        if tag == "link" and "stylesheet" in (attr.get("rel") or "").lower().split():
            raise ValueError("supply linked styles via css= or --user-style-sheet")
        if tag == "script" or tag == "base":
            raise ValueError(f"provide static HTML without <{tag}>")
        if tag == "img":
            src = (attr.get("src") or "").strip()
            if not src.lower().startswith("data:"):
                self.images.add(src)


def _render(html, folder, output_path, options, css):
    import fullbleed

    if not isinstance(html, str) or not html.strip():
        raise ValueError("expected nonempty HTML text")
    page = page_css(options)
    styles = [] if css is None else css
    if not isinstance(styles, (list, tuple)):
        styles = [styles]
    rules = [_local(path).read_text(encoding="utf-8-sig") for path in styles]
    template = _Template()
    template.feed(html)
    template.close()
    bundle = fullbleed.AssetBundle()
    font = files("fullbleed_assets").joinpath("fonts", "Inter-Variable.ttf")
    bundle.add_file(str(font), "font", trusted=True)
    for name in sorted(template.images):
        bundle.add_file(str(folder / _local(name)), "image", name=name)
    engine = fullbleed.PdfEngine()
    engine.register_bundle(bundle)
    pdf = engine.render_pdf(
        html, "\n".join(["body { font-family: Inter; }", *rules, page])
    )
    if output_path is None or output_path is False:
        return pdf
    with _local(output_path).open("xb") as stream:
        stream.write(pdf)
    return True


def from_string(input, output_path=None, options=None, *, css=None):
    """Render HTML text. Relative images resolve from the current directory."""
    return _render(input, Path.cwd(), output_path, options, css)


def from_file(input, output_path=None, options=None, *, css=None):
    """Render one UTF-8 HTML file. Resolve relative images beside that file."""
    path = _local(input)
    return _render(
        path.read_text(encoding="utf-8-sig"), path.parent, output_path, options, css
    )


def from_url(*args, **kwargs):
    raise ValueError(
        "capture a URL with a browser or supply a static template to from_file"
    )


def main():
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="A3, A4 (default), A5, Letter or Legal. Margins default to 10mm. "
        "Use [page] and [topage] in headers or footers.",
        allow_abbrev=False,
    )
    parser.add_argument(
        "--print-css", action="store_true", help="emit @page CSS and exit"
    )
    parser.add_argument("--user-style-sheet", action="append", metavar="FILE")
    for key in _VALUES + _FLAGS:
        names = [f"--{key}"]
        if key in _SHORT:
            names.insert(0, "-" + _SHORT[key])
        parser.add_argument(
            *names,
            dest=key,
            action="store_true" if key in _FLAGS else "store",
            default=argparse.SUPPRESS,
        )
    parser.add_argument("source", nargs="?", help="local HTML file or - for stdin")
    parser.add_argument("target", nargs="?", help="new PDF file or - for stdout")
    args = vars(parser.parse_args())
    src, dst = args.pop("source"), args.pop("target")
    styles = args.pop("user_style_sheet")
    emit = args.pop("print_css")
    try:
        if emit:
            if src or dst or styles:
                parser.error("--print-css takes page options only")
            sys.stdout.buffer.write(page_css(args).encode("utf-8"))
            return
        if not src or not dst:
            parser.error("supply an HTML input and PDF output")
        output = False if dst == "-" else dst
        if src == "-":
            html = sys.stdin.buffer.read().decode("utf-8-sig")
            result = from_string(html, output, args, css=styles)
        else:
            result = from_file(src, output, args, css=styles)
        if dst == "-":
            sys.stdout.buffer.write(result)
    except ModuleNotFoundError as exc:
        parser.error(f"{exc}. Install fullbleed or run with uv.")
    except (OSError, ValueError, RuntimeError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
