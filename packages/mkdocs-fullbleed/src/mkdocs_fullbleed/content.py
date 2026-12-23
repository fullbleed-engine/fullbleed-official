"""Adapt MkDocs' rendered article fragments for print without loading the web theme."""

from __future__ import annotations

import base64
import re
from dataclasses import dataclass
from io import BytesIO
from urllib.parse import unquote, urljoin, urlsplit

from bs4 import BeautifulSoup, Comment
from PIL import Image

TAGS = frozenset(
    [
        "p",
        "br",
        "hr",
        "strong",
        "em",
        "b",
        "i",
        "u",
        "del",
        "s",
        "sub",
        "sup",
        "span",
        "div",
        "a",
        "pre",
        "code",
        "kbd",
        "samp",
        "blockquote",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "ul",
        "ol",
        "li",
        "dl",
        "dt",
        "dd",
        "table",
        "caption",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "img",
        "figure",
        "figcaption",
    ]
)
CLASSES = {"admonition", "admonition-title", "tabbed-block", "note", "tip", "warning", "danger"}
SKIP = (
    "script, style, noscript, template, iframe, object, embed, audio, video, button, "
    "input, select, textarea, [hidden], [data-fullbleed-skip], .headerlink, .linenodiv"
)


@dataclass(frozen=True)
class Chapter:
    url: str
    title: str
    html: str


def local_path(page, ref):
    return unquote(urlsplit(urljoin(urljoin("/", page), ref)).path).lstrip("/")


def destination(page, href, site_url, anchors):
    """Prefer a printed chapter/heading. Leave other pages on the published site."""
    parts = urlsplit(href)
    if not parts.scheme and not parts.netloc:
        key = (local_path(page, href), unquote(parts.fragment))
        if key in anchors:
            return anchors[key]
        if not site_url:
            return None
        href = urljoin(urljoin(site_url, page), href)
        parts = urlsplit(href)
    if parts.scheme in ("https", "http") and parts.hostname and not parts.username:
        return parts.geturl()
    return None


def _image(tag, chapter, assets):
    src = tag.get("src", "")
    parts = urlsplit(src)
    alt = tag.get("alt", "")
    if parts.scheme or parts.netloc:
        tag.replace_with(alt)
        return
    file = assets.get(local_path(chapter.url, src))
    if file is None:
        raise ValueError(f"{chapter.url}: image is not a published MkDocs file: {src}")
    data = file.content_bytes
    try:
        with Image.open(BytesIO(data), formats=("PNG", "JPEG")) as image:
            kind = image.format.lower()
            width, height = image.size
            image.verify()
    except (OSError, SyntaxError, Image.DecompressionBombError) as exc:
        raise ValueError(f"{chapter.url}: use a valid PNG or JPEG for {src}") from exc
    # Reserve the same box for measurement and painting. Preserve aspect
    # ratio and use both page limits even for very tall screenshots.
    scale = min(0.75, 420 / width, 300 / height)
    for axis, px in (("width", width), ("height", height)):
        if re.fullmatch(r"[1-9]\d{0,5}", tag.get(axis, "")):
            scale = min(scale, int(tag[axis]) * 0.75 / px)
    size = f"width: {width * scale:.3f}pt; height: {height * scale:.3f}pt;"
    encoded = base64.b64encode(data).decode("ascii")
    tag.attrs = {"src": f"data:image/{kind};base64,{encoded}", "alt": alt, "style": size}


def _expand_tabs(soup):
    # Material renders the tab controls separately from the panels.
    for group in soup.select(".tabbed-set"):
        labels = group.select(":scope > .tabbed-labels > label, :scope > label")
        panels = group.select(":scope > .tabbed-content > .tabbed-block, :scope > .tabbed-block")
        for label, panel in zip(labels, panels):
            heading = soup.new_tag("p", attrs={"class": "admonition-title"})
            heading.string = label.get_text(" ", strip=True)
            panel.insert(0, heading)
            label.decompose()


def article(chapter, number, assets, anchors):
    soup = BeautifulSoup(chapter.html, "html.parser")
    for tag in soup.select(SKIP):
        tag.decompose()
    for comment in soup.find_all(string=lambda value: isinstance(value, Comment)):
        comment.extract()
    _expand_tabs(soup)
    # With the stable engine a bare list label containing inline elements
    # can otherwise break at every style change. Leave nested lists separate.
    for item in soup.find_all("li"):
        paragraph = None
        for child in list(item.contents):
            if child.name in {"ul", "ol", "p", "pre", "div", "table", "blockquote"}:
                paragraph = None
            elif paragraph is not None:
                paragraph.append(child.extract())
            elif child.name or child.strip():
                paragraph = child.wrap(soup.new_tag("p"))
    for tag in soup.find_all("pre"):
        tag.string = tag.get_text().rstrip("\n")
        if "highlight" in tag.parent.get("class", []):
            tag.parent.unwrap()
    for tag in soup.find_all("summary"):
        tag.name = "p"
        tag["class"] = ["admonition-title"]

    root_id = f"chapter-{number}"
    anchors[(local_path(chapter.url, ""), "")] = root_id
    if soup.find("h1") is None:
        title = soup.new_tag("h1")
        title.string = chapter.title
        soup.insert(0, title)
    outline = []
    for index, tag in enumerate(soup.find_all(True)):
        if tag.name == "img":
            _image(tag, chapter, assets)
        elif tag.name not in TAGS:
            tag.unwrap()
        else:
            attrs = {}
            if tag.name == "a" and tag.get("href"):
                attrs["href"] = tag["href"]
            if tag.name in ("th", "td"):
                for key in ("rowspan", "colspan"):
                    if re.fullmatch(r"[1-9]\d{0,2}", tag.get(key, "")):
                        attrs[key] = tag[key]
            if tag.name == "ol" and tag.has_attr("start"):
                attrs["start"] = tag["start"]
            classes = [c for c in tag.get("class", []) if c in CLASSES]
            if classes:
                attrs["class"] = classes
            if tag.name in ("h1", "h2", "h3", "h4", "h5", "h6", "p", "li"):
                key = f"c{number}-b{index}"
                attrs["id"] = key
                if tag.get("id"):
                    anchors.setdefault((local_path(chapter.url, ""), tag["id"]), key)
                if tag.name == "h2" and tag.get_text(strip=True):
                    outline.append((tag.get_text(strip=False).strip(), key))
            tag.attrs = attrs
    return soup, outline


def compact(s):
    return "".join(s.split())


def inline_links(soup, page, site_url, anchors):
    """Associate a link with character offsets in a *single* text block."""
    result = {}
    printable = set()
    for block in soup.select("p, li, h1, h2, h3, h4, h5, h6"):
        if not block.find("a", href=True) or block.find(["p", "li", "pre", "img"]):
            continue
        chunks, spans = [], []
        offset = 0
        for node in block.strings:
            text = compact(node)
            link = node.find_parent("a", href=True)
            if link and text:
                target = destination(page, link["href"], site_url, anchors)
                if target:
                    printable.add(id(link))
                    if spans and spans[-1][1:] == (offset, target):
                        start = spans.pop()[0]
                    else:
                        start = offset
                    spans.append((start, offset + len(text), target))
            chunks.append(text)
            offset += len(text)
        if spans:
            result[block["id"]] = ("".join(chunks), spans)
    # Never hand user-supplied URLs to the engine. Only the matched boxes become links.
    for link in soup.find_all("a"):
        link.name = "span"
        link.attrs = {"class": "reference"} if id(link) in printable else {}
    return result
