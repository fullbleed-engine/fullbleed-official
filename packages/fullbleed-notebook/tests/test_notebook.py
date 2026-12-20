"""Exercise the installed wheel from the public API and the command line."""

import base64
import json
import re
import shutil
import socket
import subprocess
import sys
from io import BytesIO
from pathlib import Path

import pytest
from PIL import Image
from pypdf import PdfReader

from fullbleed_notebook import ExportError, ExportWarning, Options, render_pdf
from fullbleed_notebook.__main__ import main
from fullbleed_notebook.render import _Document
from fullbleed_notebook.tables import dataframe_table

SAMPLE = Path(__file__).resolve().parents[1] / "examples" / "harbor.ipynb"


def book(*cells):
    return {"nbformat": 4, "cells": list(cells)}


def md(text, **kwargs):
    return {"cell_type": "markdown", "source": text, **kwargs}


def code(text, *outputs, tags=()):
    return {
        "cell_type": "code",
        "execution_count": 12,
        "source": text,
        "outputs": list(outputs),
        "metadata": {"tags": list(tags)},
    }


def display(data):
    return {"output_type": "display_data", "data": data}


def stream(text):
    return {"output_type": "stream", "name": "stdout", "text": text}


def compact(pdf):
    return re.sub(r"\s+", "", "".join(page.extract_text() for page in PdfReader(BytesIO(pdf)).pages))


def test_harbor_cli_python_and_jupyter(tmp_path):
    notebook = json.loads(SAMPLE.read_bytes())
    expected = render_pdf(notebook, Options(no_input=True, strict=True))
    report = PdfReader(BytesIO(expected))
    assert len(report.pages) == 1
    assert len(report.pages[0].images) == 1
    text = compact(expected)
    assert all(s in text for s in ("Aweekonthewater", "4,960", "3,300", "Servicenote"))
    assert "importpandas" not in text and "text/html" not in text
    standalone = tmp_path / "brief.pdf"
    subprocess.run(
        [shutil.which("fullbleed-notebook"), SAMPLE, "--no-input", "--strict", "-o", standalone],
        check=True,
    )
    assert standalone.read_bytes() == expected
    subprocess.run(
        [
            sys.executable,
            "-m",
            "nbconvert",
            "--to",
            "fullbleed",
            "--no-input",
            "--FullbleedExporter.strict=True",
            "--output-dir",
            tmp_path,
            SAMPLE,
        ],
        check=True,
    )
    assert (tmp_path / "harbor.pdf").read_bytes() == expected
    annotated = render_pdf(notebook, Options(strict=True))
    assert len(PdfReader(BytesIO(annotated)).pages) == 2
    assert "importpandas" in compact(annotated)


def test_saved_only_and_literal_cells(tmp_path, monkeypatch):
    marker = tmp_path / "should not exist"
    source = f"open({str(marker)!r}, 'w').close()"
    payload = book(
        md(["# Saved\n", "[Read more](https://example.invalid)"]),
        code(
            source,
            stream(["\x1b[31mSaved\x1b[0m ", "42\n"]),
            {"output_type": "error", "traceback": ["A", "ValueError: Missing"]},
        ),
        code("x", stream("TopSecret"), tags=["remove-cell"]),
        code("hidden", stream("Shown"), tags=["remove-input"]),
        code("Visible", stream("redacted"), tags=["remove-output"]),
        {"cell_type": "raw", "source": "<p>raw</p>"},
    )
    monkeypatch.setattr(
        socket, "create_connection", lambda *a, **kw: pytest.fail("Connection attempted")
    )
    pdf = render_pdf(payload, Options(paper="Letter", strict=True))
    assert not marker.exists()
    assert float(PdfReader(BytesIO(pdf)).pages[0].mediabox.width) == pytest.approx(612, abs=0.1)
    text = compact(pdf)
    assert all(
        s in text for s in ("In[12]", "Saved42", "ValueError:Missing", "Shown", "Visible", "<p>raw</p>")
    )
    assert not any(s in text for s in ("31m", "TopSecret", "hidden", "redacted", "example.invalid"))
    code_only = compact(render_pdf(payload, Options(no_output=True, no_prompt=True)))
    assert "Visible" in code_only and "In[12]" not in code_only and "Saved42" not in code_only


def test_nbconvert_never_executes(tmp_path):
    import nbformat
    from nbconvert.exporters import get_exporter
    from traitlets.config import Config

    exporter = get_exporter("fullbleed")
    marker = tmp_path / "should not exist"
    nb = nbformat.v4.new_notebook(
        cells=[nbformat.v4.new_code_cell(f"open({str(marker)!r}, 'w').close()")]
    )
    config = Config()
    config.ExecutePreprocessor.enabled = True
    with pytest.raises(ExportError, match="--execute"):
        exporter(config=config).from_notebook_node(nb)
    assert not marker.exists()
    pdf, resources = exporter(paper="Letter").from_notebook_node(nb)
    assert resources["output_extension"] == ".pdf"
    assert b"%PDF" in pdf and not marker.exists()


def test_annotations_and_code_wrap():
    pdf = render_pdf(book(md("## A report"), code("X" * 427 + "TAIL", stream("Y" * 175 + "LAST"))))
    text = compact(pdf)
    assert "X" * 427 + "TAIL" in text and "Y" * 175 + "LAST" in text


def test_cli_no_clobber_and_bad_input(tmp_path, capsys):
    source = tmp_path / "report.ipynb"
    output = tmp_path / "report.pdf"
    output.write_bytes(b"keep")
    source.write_text(json.dumps(book(md("# Hello"))), encoding="utf-8")
    assert main([str(source)]) == 1
    assert output.read_bytes() == b"keep"
    assert main([str(source), "--force"]) == 0
    assert "Hello" in compact(output.read_bytes())
    source.write_bytes(b"{")
    assert main([str(source), "-o", str(source), "--force"]) == 1
    assert main([str(source), "--force"]) == 1
    assert source.read_bytes() == b"{" and "Hello" in compact(output.read_bytes())
    assert "Traceback" not in capsys.readouterr().err


@pytest.mark.parametrize("fmt, mime", [("PNG", "image/png"), ("JPEG", "image/jpeg")])
def test_attachment_and_chart(fmt, mime):
    buf = BytesIO()
    Image.new("RGB", (8, 6), (15, 90, 220)).save(buf, fmt)
    image = base64.b64encode(buf.getvalue()).decode("ascii")
    payload = book(
        md("![map](attachment:old%20map)", attachments={"old map": {mime: [image[:4], image[4:]]}}),
        code("draw()", display({mime: image, "text/plain": "Figure placeholder"})),
    )
    pdf = render_pdf(payload, Options(strict=True))
    assert len(PdfReader(BytesIO(pdf)).pages[0].images) >= 1
    assert "placeholder" not in compact(pdf)


def test_external_content_and_unsupported_output(monkeypatch):
    monkeypatch.setattr(
        socket, "create_connection", lambda *a, **kw: pytest.fail("Connection attempted")
    )
    data = book(
        md(
            '![outside](https://example.invalid/map.png)\n\n![local](../local.png)\n\n<img src="file:/secret">'
        ),
        code(
            "say()",
            display({"text/html": "<script>bad()</script>", "text/plain": "alternative"}),
            display({"application/javascript": "bad()"}),
        ),
    )
    with pytest.warns(ExportWarning) as seen:
        html = _Document(Options()).compose(data)
    assert len(seen) == 4 and "<img" not in html and "<script>" not in html and "bad()" not in html
    with pytest.warns(ExportWarning):
        pdf = render_pdf(data)
    assert len(PdfReader(BytesIO(pdf)).pages[0].images) == 0
    assert "alternative" in compact(pdf) and "[Unsupportedoutput]" in compact(pdf)
    with pytest.raises(ExportError, match="Cell 1"):
        render_pdf(data, Options(strict=True))


def test_table_is_rebuilt():
    table = '<table onclick="bad()"><tr><td style="color:red">&lt;b&gt;</td></tr></table>'
    assert dataframe_table(table) == "<table><tr><td>&lt;b&gt;</td></tr></table>"
    for invalid in (
        table + table,
        table.replace("&lt;b&gt;", "<img>"),
        table[:-6],
        table.replace("<td ", '<td colspan="2" '),
        "<table></td></table>",
    ):
        assert dataframe_table(invalid) is None


@pytest.mark.parametrize(
    "data,match",
    [
        ({"nbformat": 3}, "nbformat 4"),
        (book(code("")), "Nothing to print"),
        (book(md("hello", attachments=[1])), "attachments"),
        (book(code("x", display({"image/png": "not a PNG"}))), "Invalid embedded"),
        (book({"cell_type": "code", "metadata": {"tags": 1}}), "tags"),
        (book({"cell_type": "code", "outputs": 42}), "saved outputs"),
    ],
)
def test_errors_have_context(data, match):
    with pytest.raises(ExportError, match=match):
        render_pdf(data)


def test_math_opt_in_and_unsupported_syntax():
    notebook = book(md("Mass $mc^2$.\n\n$$\n\\frac{a}{b}\n$$"))
    assert "$mc^2$" in compact(render_pdf(notebook))
    pdf = render_pdf(notebook, Options(math=True, strict=True))
    assert len(PdfReader(BytesIO(pdf)).pages[0].images) == 2
    with pytest.raises(ExportError, match="Unsupported math"):
        render_pdf(book(md(r"$\unknowncommand$")), Options(math=True, strict=True))
