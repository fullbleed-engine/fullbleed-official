"""Translate the static parts of a resolved docutils tree to print markup."""

from __future__ import annotations

import base64
import posixpath
import re
from html import escape
from io import BytesIO
from urllib.parse import unquote, urlsplit

from docutils import nodes
from PIL import Image
from sphinx import addnodes

from .navigation import compact


def destination(name, node):
    if "refid" in node:
        return (name, node["refid"])
    uri = node.get("refuri", "")
    if not uri or "\\" in uri or any(ord(c) < 32 for c in uri):
        return None
    try:
        parts = urlsplit(uri)
    except ValueError:
        return None
    if parts.scheme in {"http", "https"} and parts.hostname and parts.username is None:
        return uri
    if parts.scheme or parts.netloc or parts.query:
        return None
    path = unquote(parts.path)
    if not path:
        return (name, unquote(parts.fragment))
    if path.endswith(".html"):
        path = posixpath.normpath(posixpath.join(posixpath.dirname(name), path[:-5]))
        return (path, unquote(parts.fragment))
    return None


def image_markup(srcdir, node):
    uri = node.get("uri", "")
    alt = escape(node.get("alt", ""))
    if uri in {"", "*"} or urlsplit(uri).scheme or uri.startswith(("/", "\\")):
        return alt
    choices = node.get("candidates", {})
    local = choices.get("image/png") or choices.get("image/jpeg") or uri
    path = (srcdir / local).resolve()
    if not path.is_relative_to(srcdir.resolve()):
        raise ValueError(f"image outside source directory: {local}")
    if path.suffix.lower() not in {".png", ".jpeg", ".jpg"}:
        return alt
    data = path.read_bytes()
    try:
        with Image.open(BytesIO(data), formats=("PNG", "JPEG")) as image:
            kind = image.format.lower()
            width, height = image.size
            image.verify()
    except (OSError, SyntaxError, Image.DecompressionBombError) as exc:
        raise ValueError(f"use a valid PNG or JPEG for {local}") from exc
    scale = min(0.75, 420 / width, 300 / height)
    for axis, px in (("width", width), ("height", height)):
        size = re.fullmatch(r"([1-9]\d{0,5})(?:px)?", str(node.get(axis, "")))
        if size:
            scale = min(scale, int(size[1]) * 0.75 / px)
    box = f"width: {width * scale:.3f}pt; height: {height * scale:.3f}pt"
    src = base64.b64encode(data).decode("ascii")
    return f'<img style="{box}" alt="{alt}" src="data:image/{kind};base64,{src}">'


SKIP = (
    nodes.comment,
    nodes.raw,
    nodes.system_message,
    nodes.substitution_definition,
    nodes.pending,
    addnodes.index,
    addnodes.toctree,
    nodes.meta,
)
BLOCK_TAGS = {
    nodes.bullet_list: "ul",
    nodes.enumerated_list: "ol",
    nodes.list_item: "li",
    nodes.block_quote: "blockquote",
    nodes.table: "table",
    nodes.thead: "thead",
    nodes.tbody: "tbody",
    nodes.row: "tr",
    nodes.definition_list: "dl",
    nodes.definition: "dd",
    nodes.figure: "figure",
}
INLINE_TAGS = {
    nodes.emphasis: "em",
    nodes.strong: "strong",
    nodes.literal: "code",
    nodes.superscript: "sup",
    nodes.subscript: "sub",
    nodes.title_reference: "em",
}


class Chapter:
    def __init__(self, name, srcdir, title, index):
        self.name = name
        self.srcdir = srcdir
        self.title = title
        self.key = f"chapter-{index}"
        self.anchors = {(name, ""): self.key}
        self.headings = []
        self.links = {}
        self.has_body = False
        self.first_title = True
        self.pending_ids = []
        self.count = 0

    def translate(self, tree):
        self.html = self.block(tree)
        if self.first_title:
            self.html = f"<h1>{escape(self.title)}</h1>" + self.html

    def marker(self):
        self.count += 1
        key = f"b{self.count}-{self.key}"
        for fragment in self.pending_ids:
            self.anchors[(self.name, fragment)] = key
        self.pending_ids.clear()
        return key

    def inline(self, node, key):
        chunks, spans = [], []
        offset = 0

        def text(value):
            nonlocal offset
            chunk = compact(value)
            chunks.append(chunk)
            offset += len(chunk)
            return escape(value)

        def walk(n):
            if isinstance(n, nodes.Text):
                return text(str(n))
            if isinstance(n, SKIP):
                return ""
            if isinstance(n, nodes.image):
                return image_markup(self.srcdir, n)
            if isinstance(n, (nodes.footnote_reference, nodes.citation_reference)):
                return text("[" + n.astext() + "]")
            start = offset
            value = "".join(walk(child) for child in n.children)
            if isinstance(n, nodes.reference):
                target = destination(self.name, n)
                if target and offset > start:
                    spans.append((start, offset, target))
                    return f'<span class="reference">{value}</span>'
            tag = INLINE_TAGS.get(type(n))
            return f"<{tag}>{value}</{tag}>" if tag else value

        result = walk(node)
        if spans:
            self.links[key] = ("".join(chunks), spans)
        return result

    def block(self, node, depth=0):
        if isinstance(node, nodes.Text):
            return escape(str(node))
        if isinstance(node, SKIP):
            return ""
        if isinstance(node, nodes.target) and "refid" in node:
            return ""
        self.pending_ids.extend(node.get("ids", []))
        if isinstance(node, nodes.section):
            depth += 1
        if isinstance(node, nodes.title) and isinstance(node.parent, nodes.section):
            key = self.marker()
            if self.first_title:
                self.first_title = False
            else:
                self.has_body = True
                self.headings.append((node.astext(), key))
            level = min(max(depth, 1), 6)
            return f'<h{level} id="{key}">{self.inline(node, key)}</h{level}>'
        if isinstance(node, (nodes.literal_block, nodes.doctest_block, nodes.math_block)):
            self.has_body = True
            return f'<pre id="{self.marker()}">{escape(node.astext())}</pre>'
        if isinstance(node, addnodes.desc_signature):
            self.has_body = True
            return f'<p id="{self.marker()}" class="signature">{escape(node.astext())}</p>'
        if isinstance(node, nodes.image):
            self.has_body = True
            return image_markup(self.srcdir, node)
        if isinstance(node, nodes.transition):
            return "<hr>"
        if isinstance(node, nodes.TextElement):
            if not node.astext().strip() and not list(node.findall(nodes.image)):
                return ""
            self.has_body = True
            key = self.marker()
            kind = (
                node.tagname
                if node.tagname in {"caption", "title", "rubric", "term", "field_name", "label"}
                else "text"
            )
            return f'<p class="{kind}" id="{key}">{self.inline(node, key)}</p>'
        children = "".join(self.block(child, depth) for child in node.children)
        if isinstance(node, nodes.Admonition) and not isinstance(
            node, (addnodes.desc, addnodes.productionlist)
        ):
            heading = (
                ""
                if isinstance(node, nodes.admonition)
                else (f'<p class="title">{escape(node.tagname.capitalize())}</p>')
            )
            return f'<div class="admonition">{heading}{children}</div>'
        if isinstance(node, nodes.entry):
            tag = "th" if isinstance(node.parent.parent, nodes.thead) else "td"
            span = ""
            for attr, field in [("rowspan", "morerows"), ("colspan", "morecols")]:
                if node.get(field):
                    span += f' {attr}="{int(node[field]) + 1}"'
            return f"<{tag}{span}>{children}</{tag}>"
        tag = BLOCK_TAGS.get(type(node))
        if tag:
            start = f' start="{int(node["start"])}"' if tag == "ol" and "start" in node else ""
            return f"<{tag}{start}>{children}</{tag}>"
        return children
