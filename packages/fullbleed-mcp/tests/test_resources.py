"""Exercise the installed adapter, including file delivery and access boundaries."""
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

import pytest

from fullbleed_cli.mcp import FullbleedMcpServer as RuntimeServer
from fullbleed_mcp import FullbleedMcpServer
from fullbleed_mcp import server as adapter


def request(server, method, params=None):
    return server.handle_message({"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}})


def initialized(root, protocol="2025-11-25"):
    server = FullbleedMcpServer(root)
    result = request(server, "initialize", {"protocolVersion": protocol})["result"]
    assert result["serverInfo"]["name"] == "fullbleed-mcp"
    assert result["serverInfo"]["version"] == "0.2.0"
    assert result["capabilities"]["resources"] == {"subscribe": False, "listChanged": False}
    return server


def call(server, name, arguments):
    return request(server, "tools/call", {"name": name, "arguments": arguments})["result"]


def links(result):
    return [item for item in result["content"] if item["type"] == "resource_link"]


def read(server, link):
    content = request(server, "resources/read", {"uri": link["uri"]})["result"]["contents"][0]
    assert content["uri"] == link["uri"] and content["mimeType"] == link["mimeType"]
    return base64.b64decode(content["blob"], validate=True)


def small_pdf(root, name="output.pdf"):
    path = root / name
    path.write_bytes(b"%PDF-1.7\nfixture bytes\n%%EOF\n")
    return path


def test_tool_definitions_stay_runtime_owned(tmp_path):
    server = initialized(tmp_path)
    assert request(server, "tools/list") == request(RuntimeServer(tmp_path), "tools/list")
    result = call(server, "fullbleed_agent_contract", {})
    payload = result["structuredContent"]
    assert payload == json.loads(result["content"][0]["text"])
    assert payload["tool_adapter"]["artifact_resources"] == adapter.resource_policy()
    assert payload["tool_adapter"]["adapter_version"] == "0.2.0"
    assert request(server, "resources/templates/list")["result"] == {"resourceTemplates": []}


def test_real_preview_bytes_and_existing_structured_result(tmp_path):
    server = initialized(tmp_path)
    assert request(server, "resources/list")["result"] == {"resources": []}
    result = call(server, "fullbleed_render_preview", {
        "html": "<h1>Artifact delivery</h1><p>RESOURCE-001</p>",
        "css": "@page { size:240pt 180pt; margin:18pt } body { font:11pt Helvetica }",
        "output_dir": "preview with spaces",
    })
    assert not result.get("isError")
    payload = result["structuredContent"]
    assert payload == json.loads(result["content"][0]["text"])
    produced = links(result)
    assert [item["mimeType"] for item in produced] == ["application/pdf", "image/png"]
    expected_paths = [payload["outputs"]["pdf"], *payload["outputs"]["image_paths"]]
    for link, path in zip(produced, expected_paths):
        delivered = read(server, link)
        assert delivered == Path(path).read_bytes()
        assert len(delivered) == link["size"]
        assert not str(tmp_path) in link["uri"]
    assert hashlib.sha256(read(server, produced[0])).hexdigest() == payload["outputs"]["sha256"]
    assert len(request(server, "resources/list")["result"]["resources"]) == 2


@pytest.mark.parametrize("protocol,resource_links", [
    ("2025-11-25", True), ("2025-06-18", True),
    ("2025-03-26", False), ("2024-11-05", False),
])
def test_protocol_negotiation_preserves_older_clients(tmp_path, protocol, resource_links):
    server = initialized(tmp_path, protocol)
    result = call(server, "fullbleed_render", {
        "html": "<p>Older client</p>", "output_path": "document-without-extension",
    })
    assert not result.get("isError")
    assert bool(links(result)) is resource_links
    listed = request(server, "resources/list")["result"]["resources"]
    assert len(listed) == 1 and read(server, listed[0]).startswith(b"%PDF-")


@pytest.mark.parametrize("name,args", [
    ("fullbleed_compile_vdp", {"html": "<p>Hello {{name}}</p>",
        "css": "@page { size:240pt 180pt; margin:18pt }", "bindings": {"name": ["Ada", "Lin"]},
        "mode": "fixed_bindings", "output_path": "vdp.pdf"}),
    ("fullbleed_verify", {"html": "<p>Verify and emit</p>", "emit_pdf_path": "verified.pdf"}),
])
def test_other_pdf_producers_expose_artifacts(tmp_path, name, args):
    server = initialized(tmp_path)
    result = call(server, name, args)
    assert not result.get("isError"), result
    produced = links(result)
    assert len(produced) == 1, result
    assert read(server, produced[0]).startswith(b"%PDF-")


def test_compile_handle_then_render_exposes_pdf(tmp_path):
    server = initialized(tmp_path)
    compiled = call(server, "fullbleed_compile", {"html": "<p>Compiled artifact</p>"})
    assert not compiled.get("isError"), compiled
    assert links(compiled) == []
    result = call(server, "fullbleed_render_compiled", {
        "compile_id": compiled["structuredContent"]["compile_id"], "mode": "static", "output_path": "compiled.pdf",
    })
    assert not result.get("isError"), result
    assert len(links(result)) == 1
    assert read(server, links(result)[0]).startswith(b"%PDF-")


@pytest.mark.parametrize("uri", ["file:///etc/passwd", "https://example.com/a.pdf", "../secret.pdf", "fullbleed://artifact/unknown"])
def test_unregistered_uris_cannot_read_files(tmp_path, uri):
    server = initialized(tmp_path)
    small_pdf(tmp_path)
    assert request(server, "resources/read", {"uri": uri})["error"]["code"] == -32002


@pytest.mark.parametrize("mutation", ["replace", "delete", "grow"])
def test_stale_artifacts_fail_without_losing_the_server(tmp_path, monkeypatch, mutation):
    server = initialized(tmp_path)
    path = small_pdf(tmp_path)
    link = server._register(str(path))
    if mutation == "replace":
        path.write_bytes(b"%PDF-1.7\nprivate replacement\n")
    elif mutation == "delete":
        path.unlink()
    else:
        monkeypatch.setattr(adapter, "MAX_RESOURCE_BYTES", 64)
        path.write_bytes(b"%PDF-" + b"x" * 80)
    response = request(server, "resources/read", {"uri": link["uri"]})
    assert response["error"]["code"] == -32002
    assert "private replacement" not in json.dumps(response)
    fresh = server._register(str(small_pdf(tmp_path, "fresh.pdf")))
    assert read(server, fresh).startswith(b"%PDF-")


def test_workspace_escape_and_symlink_replacement_are_rejected(tmp_path):
    root = tmp_path / "workspace"
    root.mkdir()
    server = initialized(root)
    outside = small_pdf(tmp_path, "private.pdf")
    with pytest.raises(ValueError, match="escapes"):
        server._register(str(outside))
    path = small_pdf(root)
    link = server._register(str(path))
    path.unlink()
    path.symlink_to(outside)
    assert request(server, "resources/read", {"uri": link["uri"]})["error"]["code"] == -32002


def test_fifo_replacement_cannot_block_resource_reads(tmp_path):
    if not hasattr(os, "mkfifo"):
        pytest.skip("POSIX FIFO check runs in the Linux release gate")
    server = initialized(tmp_path)
    path = small_pdf(tmp_path)
    link = server._register(str(path))
    path.unlink()
    os.mkfifo(path)
    assert request(server, "resources/read", {"uri": link["uri"]})["error"]["code"] == -32002


def test_resource_cap_pagination_eviction_and_session_lifetime(tmp_path, monkeypatch):
    monkeypatch.setattr(adapter, "MAX_RESOURCES", 3)
    monkeypatch.setattr(adapter, "PAGE_SIZE", 2)
    server = initialized(tmp_path)
    path = small_pdf(tmp_path)
    items = [server._register(str(path)) for _ in range(3)]
    first = request(server, "resources/list")["result"]
    assert len(first["resources"]) == 2
    cursor = first["nextCursor"]
    second = request(server, "resources/list", {"cursor": cursor})["result"]
    assert second["resources"][0]["uri"] == items[2]["uri"] and "nextCursor" not in second
    fourth = server._register(str(path))
    assert request(server, "resources/read", {"uri": items[0]["uri"]})["error"]["code"] == -32002
    assert request(server, "resources/list", {"cursor": cursor})["error"]["code"] == -32602
    assert read(server, fourth).startswith(b"%PDF-")
    assert request(initialized(tmp_path), "resources/read", {"uri": fourth["uri"]})["error"]["code"] == -32002


@pytest.mark.parametrize("params", [{}, {"uri": 42}, {"uri": []}])
def test_resource_read_parameter_errors(tmp_path, params):
    assert request(initialized(tmp_path), "resources/read", params)["error"]["code"] == -32602


@pytest.mark.parametrize("cursor", [42, "bad", "bad:1", "bad:-1", "bad:1:2"])
def test_invalid_resource_cursor(tmp_path, cursor):
    assert request(initialized(tmp_path), "resources/list", {"cursor": cursor})["error"]["code"] == -32602


def test_size_limit_and_unrecognized_files_keep_original_tool_result(tmp_path, monkeypatch):
    monkeypatch.setattr(adapter, "MAX_RESOURCE_BYTES", 16)
    server = initialized(tmp_path)
    result = call(server, "fullbleed_render", {"html": "<p>Too large for delivery</p>", "output_path": "large.pdf"})
    assert not result.get("isError") and result["structuredContent"]["ok"]
    assert links(result) == []
    assert Path(result["structuredContent"]["outputs"]["pdf"]).is_file()
    assert request(server, "resources/list")["result"] == {"resources": []}
    other = tmp_path / "secret.pdf"
    other.write_bytes(b"not a PDF")
    with pytest.raises(ValueError, match="signature"):
        server._register(str(other))


def test_tool_errors_and_inspections_do_not_register_files(tmp_path):
    server = initialized(tmp_path)
    result = call(server, "fullbleed_render", {"output_path": "no-source.pdf"})
    assert result["isError"] and links(result) == []
    assert request(server, "resources/list")["result"] == {"resources": []}
    inspection = call(server, "fullbleed_inspect", {"path": str(tmp_path.parent / "outside.pdf")})
    assert inspection["isError"] and links(inspection) == []


def test_registration_checks_renderer_hash_before_exposing_bytes(tmp_path):
    server = initialized(tmp_path)
    path = small_pdf(tmp_path)
    with pytest.raises(ValueError, match="digest"):
        server._register(str(path), "0" * 64)
    assert request(server, "resources/list")["result"] == {"resources": []}


def test_installed_stdio_recovers_from_malformed_json(tmp_path):
    lines = ["{", json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
             json.dumps({"jsonrpc": "2.0", "id": 2, "method": "resources/list"}),
             json.dumps({"jsonrpc": "2.0", "id": 3, "method": "ping"})]
    run = subprocess.run([sys.executable, "-I", "-m", "fullbleed_mcp", "--root", str(tmp_path)],
                         input="\n".join(lines) + "\n", text=True, capture_output=True, timeout=20)
    assert run.returncode == 0, run.stderr
    responses = [json.loads(line) for line in run.stdout.splitlines()]
    assert len(responses) == 3
    assert responses[0]["error"]["code"] == -32700
    assert responses[1] == {"jsonrpc": "2.0", "id": 2, "result": {"resources": []}}
    assert responses[2] == {"jsonrpc": "2.0", "id": 3, "result": {}}
