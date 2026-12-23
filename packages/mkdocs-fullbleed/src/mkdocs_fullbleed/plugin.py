"""Collect MkDocs pages before the theme adds navigation and search."""

from __future__ import annotations

import logging
import re
from html import escape
from pathlib import Path
from urllib.parse import unquote

from mkdocs.config import config_options as opt
from mkdocs.config.base import Config
from mkdocs.exceptions import PluginError
from mkdocs.plugins import BasePlugin, event_priority
from mkdocs.utils import get_relative_url

from .book import Handbook
from .content import Chapter

log = logging.getLogger("mkdocs.plugins.fullbleed")


class Settings(Config):
    enabled = opt.Type(bool, default=True)
    output_path = opt.Type(str, default="handbook.pdf")
    title = opt.Optional(opt.Type(str))
    subtitle = opt.Type(str, default="")
    toc_depth = opt.Choice((1, 2), default=1)
    pages = opt.ListOfItems(opt.Type(str), default=[])
    paper = opt.Choice(("A4", "Letter"), default="A4")
    extra_css = opt.Optional(opt.File(exists=True))
    font_files = opt.ListOfItems(opt.File(exists=True), default=[])
    download_label = opt.Type(str, default="")


def destination(site_dir, relative):
    parts = relative.split("/")
    if not relative.endswith(".pdf") or any(
        not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", part)
        or part.endswith(".")
        or re.fullmatch(r"(?:aux|prn|com[1-9]|lpt[1-9]|nul|con)(?:\..*)?", part, re.IGNORECASE)
        for part in parts
    ):
        raise PluginError("fullbleed: use a relative output_path such as downloads/guide.pdf")
    root = Path(site_dir).resolve()
    target = root / relative
    if not target.resolve().is_relative_to(root) or target.is_symlink():
        raise PluginError("fullbleed: output_path must stay inside site_dir")
    return target


class HandbookPlugin(BasePlugin[Settings]):
    preview = False
    dirty = False

    def on_startup(self, *, command, dirty):
        self.preview = command == "serve"
        self.dirty = dirty

    @event_priority(-100)
    def on_nav(self, nav, *, config, files):
        self.active = self.config.enabled and not self.preview
        if not self.active:
            return
        if self.dirty:
            raise PluginError("fullbleed: run a clean mkdocs build so all chapters are present")
        destination(config.site_dir, self.config.output_path)
        self.assets = {}
        for file in files:
            if not file.inclusion.is_included():
                continue
            if file.dest_uri.casefold() == self.config.output_path.casefold():
                raise PluginError(f"fullbleed: {file.src_uri} already uses output_path")
            if file.is_media_file():
                self.assets[unquote(file.url)] = file

        available = {p.file.src_uri: p for p in nav.pages if p.file.inclusion.is_included()}
        self.order = self.config.pages or list(available)
        if not self.order or len(set(self.order)) != len(self.order):
            raise PluginError("fullbleed: select at least one chapter, with no duplicates")
        for path in self.order:
            if path not in available:
                raise PluginError(f"fullbleed: {path} is not a published page in the navigation")
        self.chapters = {}

    @event_priority(-100)
    def on_page_content(self, html, *, page, config, files):
        path = page.file.src_uri
        if not self.active or path not in self.order:
            return
        self.chapters[path] = Chapter(page.url, page.title or path, html)
        label = self.config.download_label
        if label:
            href = get_relative_url(self.config.output_path, page.url)
            return (
                f'<p class="fullbleed-download"><a href="{escape(href)}" download>{escape(label)}</a></p>\n'
                + html
            )

    @event_priority(-100)
    def on_post_build(self, *, config):
        if not self.active:
            return
        try:
            chapters = []
            for path in self.order:
                if path not in self.chapters:
                    raise ValueError(f"missing {path}, run a clean mkdocs build")
                chapters.append(self.chapters[path])
            css = Path(self.config.extra_css).read_text("utf-8") if self.config.extra_css else ""
            book = Handbook(
                chapters,
                self.config.title or config.site_name,
                self.config.subtitle,
                self.config.paper,
                self.config.font_files,
                css,
                config.site_url,
                self.assets,
                toc_depth=self.config.toc_depth,
            )
            data = book.render()
            target = destination(config.site_dir, self.config.output_path)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as out:
                out.write(data)
            log.info("Wrote %d chapters to %s", len(chapters), target)
        except (OSError, ValueError, RuntimeError) as exc:
            raise PluginError(f"fullbleed: {exc}") from exc
