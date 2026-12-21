"""Opt-in, in-memory HTML stylesheet links in installed engines and the CLI."""

from io import BytesIO
import json

import fullbleed
from fullbleed_cli import cli
from pypdf import PdfReader
import pytest


BODY = "<p>Receipt</p>"
LINK = '<link rel="stylesheet" href="/static/app.css">'
BLUE = "@page {size: 240pt 180pt; margin: 12pt} p {color: blue}"
RED = "p {color: red}"


def test_linked_css_is_scoped_to_engine_and_compilation(capfd):
    assert fullbleed.build_features()["linked_stylesheets"]
    engine = fullbleed.PdfEngine()
    control = fullbleed.PdfEngine()
    expected = control.render_pdf(BODY, BLUE)
    plain = control.render_pdf(BODY, "")
    assert expected != plain
    engine.register_stylesheet(href="/static/app.css", css=BLUE)
    html = LINK + BODY
    compiled = engine.compile_pdf(html, "")
    assert engine.render_pdf(html, "") == expected
    assert engine.render_pdf(BODY, "") == plain
    assert engine.render_pdf(html, "") == expected
    assert "No CSS registered" not in capfd.readouterr().err
    assert control.render_pdf(html, "") == plain
    assert "/static/app.css" in capfd.readouterr().err
    engine.register_stylesheet("/static/app.css", RED)
    assert engine.render_pdf(html, "") == control.render_pdf(BODY, RED)
    assert compiled.render_pdf() == expected
    with pytest.raises(ValueError, match="href"):
        engine.register_stylesheet("", BLUE)


def test_linked_css_uses_document_order_print_media_and_the_existing_cascade(tmp_path):
    engine = fullbleed.PdfEngine()
    bundle = fullbleed.AssetBundle()
    path = tmp_path / "base.css"
    path.write_text("p {color: green}", encoding="utf-8")
    bundle.add_file(str(path), fullbleed.AssetKind.Css)
    engine.register_bundle(bundle)
    engine.register_stylesheet("/static/app.css", BLUE)
    style = f"<style>{RED}</style>"
    control = fullbleed.PdfEngine()
    green = control.render_pdf(BODY, "p {color: green}")
    blue = control.render_pdf(BODY, BLUE)
    red = control.render_pdf(BODY, BLUE + RED)
    assert len({bytes(green), bytes(blue), bytes(red)}) == 3
    assert engine.render_pdf(LINK + style + BODY, "") == red
    assert engine.render_pdf(style + LINK + BODY, "") == blue
    assert engine.render_pdf(LINK + style + LINK + BODY, "") == blue
    assert engine.render_pdf(LINK + BODY, RED) == red
    assert engine.render_pdf(LINK.replace("<link", '<link media="screen"') + BODY, "") == green
    assert engine.render_pdf(LINK.replace("<link", '<link media="print"') + BODY, "") == blue


def test_unregistered_links_never_load_local_files(tmp_path, monkeypatch, capfd):
    monkeypatch.chdir(tmp_path)
    existing = tmp_path / "exists.css"
    existing.write_text(BLUE, encoding="utf-8")
    engine = fullbleed.PdfEngine()
    engine.register_stylesheet("./exists.css", BLUE)
    expected = engine.render_pdf(BODY, "")
    for href in ("exists.css", existing.as_uri(), "https://example.invalid/exists.css"):
        html = f'<link rel="stylesheet" href="{href}">{BODY}'
        assert engine.render_pdf(html, "") == expected
        assert href in capfd.readouterr().err


def test_linked_parse_errors_and_imports_do_not_swallow_the_next_sheet(capfd):
    engine = fullbleed.PdfEngine()
    engine.register_stylesheet("/static/app.css", "/* unfinished")
    engine.register_stylesheet("next.css", '@import "unused.css";' + RED)
    html = LINK + '<link rel="stylesheet" href="next.css">' + BODY
    assert engine.render_pdf(html, "") == engine.render_pdf(BODY, RED)
    warnings = capfd.readouterr().err
    assert "stylesheet_index=0" in warnings
    assert "@import" in warnings and "unused.css" in warnings
    assert "No CSS registered" not in warnings


def test_cli_link_css_plan_render_verify_and_repro(tmp_path, capsys):
    href = "https://example.invalid/app.css?x=1&y=2"
    first = tmp_path / "layout.css"
    first.write_text(BLUE, encoding="utf-8")
    second = tmp_path / "colors.css"
    second.write_text(RED, encoding="utf-8")
    html = LINK + '<link rel="stylesheet" href="https://example.invalid/app.css?x=1&amp;y=2">' + BODY
    args = [
        "--html-str", html, "--link-css", href, str(second),
        "--link-css", "/static/app.css", str(first),
    ]
    assert cli.main(["--json-only", "plan", *args]) == 0
    plan = json.loads(capsys.readouterr().out)
    assert plan["warnings"] == []
    assert plan["manifest"]["css"]["links"] == [
        {"href": href, "path": str(second)},
        {"href": "/static/app.css", "path": str(first)},
    ]
    pdf = tmp_path / "receipt.pdf"
    record = tmp_path / "repro.json"
    render = ["--json-only", "render", *args, "--out", str(pdf), "--repro-record", str(record)]
    assert cli.main(render) == 0
    output = pdf.read_bytes()
    page = PdfReader(BytesIO(output)).pages[0]
    assert (page.mediabox.width, page.mediabox.height) == (240, 180)
    before = json.loads(record.read_text(encoding="utf-8"))
    verified = tmp_path / "verified.pdf"
    assert cli.main(["--json-only", "verify", *args, "--emit-pdf", str(verified)]) == 0
    assert verified.read_bytes() == output
    second.write_text(RED + " /* same paint */", encoding="utf-8")
    assert cli.main(render) == 0
    after = json.loads(record.read_text(encoding="utf-8"))
    assert before["input_fingerprint_sha256"] != after["input_fingerprint_sha256"]
    assert before["output_pdf_sha256"] == after["output_pdf_sha256"]


def test_cli_missing_mapping_file_fails_before_writing_pdf(tmp_path, capsys):
    pdf = tmp_path / "missing.pdf"
    assert cli.main([
        "--json-only", "render", "--html-str", LINK + BODY, "--out", str(pdf),
        "--link-css", "/static/app.css", str(tmp_path / "missing.css"),
    ]) == 3
    error = json.loads(capsys.readouterr().out)
    assert not error["ok"] and "missing.css" in error["message"]
    assert not pdf.exists()
