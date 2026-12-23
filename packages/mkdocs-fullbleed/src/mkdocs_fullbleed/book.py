"""Lay out the book and measure its printed contents against the same PDF."""

from __future__ import annotations

from html import escape
from importlib.resources import files

from fullbleed import PdfEngine

from .content import Chapter, article, inline_links
from .navigation import finish, positions


class Handbook:
    def __init__(
        self,
        chapters: list[Chapter],
        title,
        subtitle,
        paper,
        fonts,
        css,
        site_url,
        assets,
        *,
        toc_depth=1,
    ):
        bundled = files("fullbleed_assets").joinpath("fonts")
        self.engine = PdfEngine(
            document_title=title,
            font_files=[
                *fonts,
                str(bundled / "Inter-Variable.ttf"),
                str(bundled / "NotoSans-Regular.ttf"),
            ],
        )
        defaults = files("mkdocs_fullbleed").joinpath("print.css").read_text("utf-8")
        self.css = defaults + f"\n@page {{ size: {paper}; }}\n" + css
        self.chapters = chapters
        self.title = escape(title)
        self.subtitle = escape(subtitle)
        self.inline = {}
        self.headings = []
        self.contents = {}
        anchors = {}
        fragments = []
        for i, chapter in enumerate(chapters, 1):
            soup, headings = article(chapter, i, assets, anchors)
            self.headings.append(headings)
            self.contents[f"chapter-{i}"] = chapter.title
            if toc_depth == 2:
                for label, key in headings:
                    self.contents[key] = label
            fragments.append(soup)
        body = []
        for i, (chapter, soup) in enumerate(zip(chapters, fragments), 1):
            self.inline.update(inline_links(soup, chapter.url, site_url, anchors))
            body.append(
                f'<p id="chapter-{i}" class="chapter">CHAPTER {i:02d} &nbsp;/&nbsp; BACK TO CONTENTS</p>'
            )
            body.append(str(soup))
        self.body = "\n".join(body)

    def document(self, page_numbers):
        entries = []
        for key, title in self.contents.items():
            page = page_numbers.get(key, 0)
            kind = "entry" if key.startswith("chapter-") else "subentry"
            entries.append(
                f'<p class="{kind}" id="toc-{key}"><strong>{page:02d}</strong>'
                f" &nbsp; &nbsp; {escape(title)}</p>"
            )
        subtitle = f'<p class="subtitle">{self.subtitle}</p>' if self.subtitle else ""
        return (
            '<!doctype html><html><head><meta charset="utf-8"></head><body>'
            '<p class="edition" id="cover">FIELD GUIDE</p>'
            f'<h1 class="cover">{self.title}</h1>{subtitle}'
            '<p class="contents">PAGE &nbsp; &nbsp; / &nbsp; &nbsp; CONTENTS</p>'
            + "\n".join(entries)
            + "\n"
            + self.body
            + "</body></html>"
        )

    def render(self):
        numbers = {}
        for _ in range(4):
            html = self.document(numbers)
            pdf, missing, trace = (
                self.engine.render_pdf_with_glyph_report_and_render_time_reading_order_trace(
                    html, self.css
                )
            )
            if missing:
                raise ValueError(f"missing glyphs, supply font_files and extra_css: {missing[:3]}")
            runs = positions(trace)
            for key in ("cover", *self.contents, *(f"toc-{k}" for k in self.contents)):
                if not runs.get(key):
                    raise ValueError(f"cannot locate printed destination {key}")
            actual = {key: runs[key][0].page + 1 for key in self.contents}
            if actual == numbers:
                return finish(pdf, runs, self.chapters, self.headings, self.inline, self.contents)
            numbers = actual
        raise ValueError("contents page numbers did not stabilize, check print CSS")
