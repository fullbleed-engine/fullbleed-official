"""Collect the resolved Sphinx sources in reading order and write one PDF."""

from __future__ import annotations

import re
from html import escape
from importlib.resources import files
from pathlib import Path
from tempfile import NamedTemporaryFile
from typing import ClassVar

from fullbleed import PdfEngine
from sphinx import addnodes
from sphinx.builders import Builder
from sphinx.errors import SphinxError
from sphinx.util import logging

from .document import Chapter, image_markup
from .navigation import finish, positions

log = logging.getLogger(__name__)


def collect(env, srcdir, root_doc):
    seen = set()
    chapters = []
    anchors = {}

    def visit(name):
        if name in seen or name not in env.found_docs:
            return
        seen.add(name)
        # Resolve domains, references and only directives, but keep the original
        # toctrees. Sphinx's HTML toctree expansion would lose hidden chapters.
        tree = env.get_doctree(name)
        env.apply_post_transforms(tree, name)
        children = [child for t in tree.findall(addnodes.toctree) for child in t["includefiles"]]
        title = env.titles[name].astext().strip() or name
        chapter = Chapter(name, srcdir, title, len(chapters) + 1)
        chapter.translate(tree)
        if chapter.has_body or not children:
            chapters.append(chapter)
            anchors.update(chapter.anchors)
        else:
            for key in chapter.anchors:
                anchors[key] = "cover"
        for child in children:
            visit(child)

    visit(root_doc)
    if not chapters:
        raise ValueError("no documents found in the root toctree")
    return chapters, anchors


def document(title, subtitle, cover, chapters, numbers):
    html = [
        '<!doctype html><html><head><meta charset="utf-8"></head><body>',
        '<p id="cover" class="edition">HANDBOOK</p>',
        f'<h1 class="cover">{escape(title)}</h1>',
        f'<p class="subtitle">{escape(subtitle)}</p>' if subtitle else "",
        f'<div class="art">{cover}</div>' if cover else "",
        '<p class="contents">PAGE &nbsp; &nbsp; / &nbsp; &nbsp; CONTENTS</p>',
    ]
    for chapter in chapters:
        page = numbers.get(chapter.key, 0)
        html.append(
            f'<p class="entry" id="toc-{chapter.key}"><strong>{page:02d}</strong>'
            f" &nbsp; &nbsp; {escape(chapter.title)}</p>"
        )
    for i, chapter in enumerate(chapters, 1):
        html.append(
            f'<p id="{chapter.key}" class="chapter">{i:02d} &nbsp; / &nbsp; BACK TO CONTENTS</p>'
        )
        html.append(chapter.html)
    return "\n".join(html) + "</body></html>"


def render(config, confdir, srcdir, chapters, anchors):
    paper = config.fullbleed_paper.lower()
    if paper not in {"a4", "letter"}:
        raise ValueError("fullbleed_paper must be A4 or Letter")
    title = config.fullbleed_title or config.project
    subtitle = "   /   ".join(v for v in (config.author, config.release) if v and v != "unknown")
    css = files("sphinx_fullbleed").joinpath("print.css").read_text("utf-8")
    css += f"\n@page {{ size: {paper}; }}\n"
    if config.fullbleed_css:
        css += (confdir / config.fullbleed_css).read_text("utf-8")
    bundled = files("fullbleed_assets").joinpath("fonts")
    fonts = [str((confdir / name).resolve(strict=True)) for name in config.fullbleed_fonts]
    engine = PdfEngine(
        document_title=title,
        font_files=[
            *fonts,
            str(bundled / "Inter-Variable.ttf"),
            str(bundled / "NotoSans-Regular.ttf"),
        ],
    )
    cover = ""
    if config.fullbleed_cover_image:
        cover = image_markup(srcdir, {"uri": config.fullbleed_cover_image})
        if not cover:
            raise ValueError(
                "fullbleed_cover_image needs a local PNG or JPEG in the source directory"
            )
    numbers = {}
    for _ in range(4):
        html = document(title, subtitle, cover, chapters, numbers)
        pdf, missing, trace = (
            engine.render_pdf_with_glyph_report_and_render_time_reading_order_trace(html, css)
        )
        if missing:
            raise ValueError(
                f"missing glyphs, check fullbleed_fonts and fullbleed_css: {missing[:3]}"
            )
        runs = positions(trace)
        keys = [c.key for c in chapters]
        for key in ("cover", *keys, *(f"toc-{k}" for k in keys)):
            if not runs.get(key):
                raise ValueError(f"cannot locate printed destination {key}")
        actual = {key: runs[key][0].page + 1 for key in keys}
        if actual == numbers:
            return finish(pdf, runs, chapters, anchors)
        numbers = actual
    raise ValueError("contents page numbers did not stabilize, check fullbleed_css")


class FullbleedBuilder(Builder):
    name = "fullbleed"
    format = "pdf"
    allow_parallel = False  # One paginated book with shared destinations.
    epilog = "Fullbleed wrote the PDF in %(outdir)s."
    supported_image_types: ClassVar[list[str]] = ["image/png", "image/jpeg"]
    # Keep Sphinx's download and conversion transforms off this path.
    supported_remote_images = True
    supported_data_uri_images = True

    def get_outdated_docs(self):
        return "one PDF from the root toctree"

    def get_target_uri(self, docname, typ=None):
        # Domains resolve links relative to the source, before pagination.
        return docname + ".html"

    def write_documents(self, docnames):
        filename = self.config.fullbleed_filename
        if not re.fullmatch(r"[\w-][\w. -]*\.pdf", filename, flags=re.IGNORECASE):
            raise SphinxError("fullbleed_filename must be a single PDF filename")
        target = Path(self.outdir) / filename
        try:
            chapters, anchors = collect(self.env, Path(self.srcdir), self.config.root_doc)
            pdf = render(
                self.config, Path(self.confdir or self.srcdir), Path(self.srcdir), chapters, anchors
            )
            temp = None
            try:
                with NamedTemporaryFile(dir=target.parent, suffix=".tmp", delete=False) as stream:
                    temp = Path(stream.name)
                    stream.write(pdf)
                temp.replace(target)
            finally:
                if temp is not None:
                    temp.unlink(missing_ok=True)
        except (OSError, ValueError, TypeError, RuntimeError) as exc:
            raise SphinxError(f"fullbleed: {exc}") from exc
        log.info("Wrote %s (%d chapters)", filename, len(chapters))
