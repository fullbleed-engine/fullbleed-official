# SPDX-License-Identifier: MIT
"""Read a simple dataframe table, without copying arbitrary HTML into the report."""

from html import escape
from html.parser import HTMLParser


class _Table(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows = []
        self.table = self.row = self.multiple = False
        self.cell = None
        self.invalid = False

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.invalid |= self.table or self.multiple
            self.table = True
        elif self.table:
            if tag == "tr":
                self.invalid |= self.row
                self.row = True
                self.rows.append([])
            elif tag in {"td", "th"}:
                self.invalid |= not self.row or self.cell is not None
                self.invalid |= any(k in {"rowspan", "colspan"} and v != "1" for k, v in attrs)
                self.cell = tag
                self.text = []
            elif tag == "br" and self.cell:
                self.text.append("\n")
            elif tag not in {"thead", "tbody", "tfoot"}:
                self.invalid = True

    def handle_endtag(self, tag):
        if not self.table:
            return
        if tag == "table":
            self.invalid |= self.row
            self.table = False
            self.multiple = True
        elif tag == "tr":
            self.invalid |= not self.row or self.cell is not None
            self.row = False
        elif tag in {"td", "th"}:
            if self.cell != tag or not self.row:
                self.invalid = True
                return
            self.rows[-1].append((tag, "".join(self.text).strip()))
            self.cell = None

    def handle_data(self, data):
        if self.cell:
            self.text.append(data)


def dataframe_table(html):
    """Return an escaped table or None so the MIME selector can fall back to text."""
    parsed = _Table()
    parsed.feed(html)
    parsed.close()
    rows = parsed.rows
    if parsed.invalid or parsed.table or parsed.cell or not rows or not rows[0]:
        return None
    if len(rows[0]) > 10 or len(rows) > 500 or any(len(r) != len(rows[0]) for r in rows):
        return None
    result = ["<table>"]
    header = False
    for i, row in enumerate(rows):
        if i == 0 and all(tag == "th" for tag, _ in row):
            result.append("<thead>")
            header = True
        result.append("<tr>")
        for tag, value in row:
            result.append(f"<{tag}>{escape(value)}</{tag}>")
        result.append("</tr>")
        if i == 0 and header:
            result.append("</thead>")
    return "".join(result) + "</table>"
