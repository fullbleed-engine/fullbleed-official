"""Attach PDF destinations to the final render, in points."""

from __future__ import annotations

from collections import defaultdict
from dataclasses import dataclass
from io import BytesIO

from pypdf import PdfReader, PdfWriter
from pypdf.annotations import Link
from pypdf.generic import Fit


def compact(text):
    return "".join(text.split())


@dataclass(frozen=True)
class Run:
    page: int
    text: str
    left: float
    bottom: float
    right: float
    top: float


def positions(trace):
    """Fullbleed measures from the top. PDF rectangles start at the bottom."""
    runs = defaultdict(list)
    for page in trace["pages"]:
        for block in page["blocks"]:
            key = (block.get("owner") or {}).get("id")
            text = compact(block.get("text", ""))
            if not key or not text:
                continue
            x, y, w, h = (block[k] for k in ("x", "y", "w", "h"))
            top = page["height"] - y
            runs[key].append(Run(page["page_index"], text, x, top - h, x + w, top))
    return runs


def match_links(runs, text, spans):
    """Do not guess coordinates from a repeated label or a reflowed substring."""
    if "".join(run.text for run in runs) != text:
        return
    boundaries = {0: 0}
    offset = 0
    for i, run in enumerate(runs):
        offset += len(run.text)
        boundaries[offset] = i + 1
    for start, stop, target in spans:
        if start in boundaries and stop in boundaries:
            yield runs[boundaries[start] : boundaries[stop]], target


def lines(runs):
    line = []
    for run in runs:
        if line and (run.page != line[0].page or abs(run.bottom - line[0].bottom) > 2):
            yield line
            line = []
        line.append(run)
    if line:
        yield line


def finish(pdf, runs, chapters, anchors):
    """Keep the engine's pages, metadata, fonts and text. Add navigation only."""
    reader = PdfReader(BytesIO(pdf))
    writer = PdfWriter(clone_from=reader)
    writer.pdf_header = reader.pdf_header
    for page in writer.pages:
        # The plugin owns navigation even if a newer renderer emits annotations.
        if "/Annots" in page:
            raise ValueError("unexpected annotations in the source PDF")

    def point(key):
        first = runs[key][0]
        height = float(writer.pages[first.page].mediabox.height)
        top = (
            height if key == "cover" or key.startswith("chapter-") else min(first.top + 24, height)
        )
        return first.page, Fit.xyz(left=0, top=top)

    def link(boxes, target):
        if target.startswith(("https://", "http://")):
            args = {"url": target}
        elif runs.get(target):
            page, fit = point(target)
            args = {"target_page_index": page, "fit": fit}
        else:
            return
        for group in lines(boxes):
            rect = (
                min(b.left for b in group),
                min(b.bottom for b in group),
                max(b.right for b in group),
                max(b.top for b in group),
            )
            writer.add_annotation(group[0].page, Link(rect=rect, **args))

    writer.add_outline_item("Contents", 0)
    for chapter in chapters:
        page, fit = point(chapter.key)
        entry = writer.add_outline_item(chapter.title, page, fit=fit)
        for label, anchor in chapter.headings:
            if runs.get(anchor):
                subpage, subfit = point(anchor)
                writer.add_outline_item(label, subpage, parent=entry, fit=subfit)
        link(runs[chapter.key], "cover")
        link(runs[f"toc-{chapter.key}"], chapter.key)
        for key, (text, spans) in chapter.links.items():
            for boxes, target in match_links(runs.get(key, []), text, spans):
                dest = anchors.get(target) if isinstance(target, tuple) else target
                if dest:
                    link(boxes, dest)
    result = BytesIO()
    writer.write(result)
    return result.getvalue()
