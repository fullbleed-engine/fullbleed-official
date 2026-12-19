# SPDX-License-Identifier: MIT
"""The demo owns a fresh project and only uses the installed renderer."""

import json
from pathlib import Path

import pytest

from fullbleed_cli import cli
from fullbleed_cli.scaffold_templates.new.invoice import report


def test_demo_schema_and_default_output(tmp_path, monkeypatch, capsys):
    monkeypatch.chdir(tmp_path)
    assert cli.main(["--schema", "demo"]) == 0
    schema = json.loads(capsys.readouterr().out)
    assert schema["target"] == "fullbleed.demo.v1"
    assert "preview_paths" in schema["definition"]["required"]
    assert not list(tmp_path.iterdir())

    def render(root):
        assert root == tmp_path / "fullbleed-demo"
        assert (root / "report.py").is_file()
        assert "invoice_number" in json.loads((root / "data.json").read_bytes())
        return {"pdf_path": "invoice.pdf", "preview_paths": ["invoice_page1.png"]}

    monkeypatch.setattr(report, "render", render)
    assert cli.main(["demo"]) == 0
    result = capsys.readouterr()
    assert not result.err
    for hint in ("invoice.pdf", "invoice_page1.png", "data.json", "python report.py", "uv run"):
        assert hint in result.out


@pytest.mark.parametrize("form", ["empty", "file", "edited"])
def test_demo_rejects_existing_path_before_writing(tmp_path, form, capsys):
    target = tmp_path / "my project"
    if form == "file":
        target.write_bytes(b"keep me")
    else:
        target.mkdir()
        if form == "edited":
            (target / "data.json").write_bytes(b"keep me")

    with pytest.raises(SystemExit) as error:
        cli.main(["demo", str(target), "--json"])
    assert error.value.code == 1
    result = json.loads(capsys.readouterr().out)
    assert result["code"] == "FILE_EXISTS" and result["ok"] is False
    assert Path(result["artifact_path"]) == target
    assert list(tmp_path.iterdir()) == [target]
    if form == "file":
        assert target.read_bytes() == b"keep me"
    elif form == "empty":
        assert not list(target.iterdir())
    else:
        assert list(target.iterdir()) == [target / "data.json"]
        assert (target / "data.json").read_bytes() == b"keep me"


def test_demo_render_error_is_not_success(tmp_path, monkeypatch, capsys):
    def fail(root):
        raise RuntimeError("render failed")

    monkeypatch.setattr(report, "render", fail)
    assert cli.main(["--json", "demo", str(tmp_path / "project")]) == 3
    error = json.loads(capsys.readouterr().out)
    assert error["ok"] is False and error["command"] == "demo"
    assert "render failed" in error["message"]
