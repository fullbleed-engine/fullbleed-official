"""Local artifact delivery around the runtime-owned Fullbleed MCP tools."""

from __future__ import annotations

import argparse
import base64
from collections import OrderedDict
import hashlib
from importlib.metadata import version
import json
import os
from pathlib import Path
import stat
import sys
from typing import Any, Mapping
import uuid

from fullbleed_cli.mcp import FullbleedMcpServer as RuntimeServer, RpcError


MAX_RESOURCE_BYTES = 16 * 1024 * 1024
MAX_RESOURCES = 128
PAGE_SIZE = 32
GENERATING_TOOLS = frozenset({
    "fullbleed_render", "fullbleed_render_preview", "fullbleed_render_compiled",
    "fullbleed_compile_vdp", "fullbleed_verify",
})
MIME_TYPES = {".pdf": "application/pdf", ".png": "image/png"}


def resource_policy() -> dict[str, Any]:
    """The same policy is advertised and enforced by the installed adapter."""
    return {
        "schema": "fullbleed.mcp_artifact_resources.v1",
        "methods": ["resources/list", "resources/read", "resources/templates/list"],
        "mime_types": list(MIME_TYPES.values()),
        "max_resource_bytes": MAX_RESOURCE_BYTES,
        "max_resources": MAX_RESOURCES,
        "lifetime": "Current server session; oldest resources are evicted at the limit.",
        "scope": "Generated PDF and PNG outputs only; reads require unchanged bytes inside the workspace.",
        "delivery": "Base64 blobs through resources/read; resource links require MCP 2025-06-18 or newer.",
    }


class FullbleedMcpServer(RuntimeServer):
    """Reuse engine tools and expose their generated PDF/PNG artifacts to clients."""

    def __init__(self, root: Path | str) -> None:
        super().__init__(root)
        self._resources: OrderedDict[str, dict[str, Any]] = OrderedDict()
        self._resource_revision = uuid.uuid4().hex
        self._resource_links = False

    def _artifact_bytes(self, path: Path) -> bytes:
        resolved = self._path(str(path), must_exist=True)
        if resolved != path:
            raise ValueError("Artifact path changed")
        info = resolved.stat()
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_RESOURCE_BYTES:
            raise ValueError("Artifact exceeds the resource size limit or is not a regular file")
        flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_NOFOLLOW", 0)
        with os.fdopen(os.open(resolved, flags), "rb") as handle:
            info = os.fstat(handle.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_RESOURCE_BYTES:
                raise ValueError("Artifact exceeds the resource size limit or is not a regular file")
            data = handle.read(MAX_RESOURCE_BYTES + 1)
        if len(data) > MAX_RESOURCE_BYTES:
            raise ValueError("Artifact exceeds the resource size limit")
        return data

    def _register(self, raw: str, expected_sha256: str | None = None) -> dict[str, Any]:
        path = self._path(raw, must_exist=True)
        data = self._artifact_bytes(path)
        if data.startswith(b"%PDF-"):
            mime = "application/pdf"
        elif data.startswith(b"\x89PNG\r\n\x1a\n"):
            mime = "image/png"
        else:
            raise ValueError("Unsupported artifact signature")
        digest = hashlib.sha256(data).hexdigest()
        if expected_sha256 is not None and digest != expected_sha256:
            raise ValueError("Artifact no longer matches the renderer's digest")
        uri = "fullbleed://artifact/" + uuid.uuid4().hex
        resource = {"uri": uri, "name": path.name, "mimeType": mime, "size": len(data)}
        self._resources[uri] = {"resource": resource, "path": path,
                                "sha256": digest}
        while len(self._resources) > MAX_RESOURCES:
            self._resources.popitem(last=False)
        self._resource_revision = uuid.uuid4().hex
        return {"type": "resource_link", **resource}

    def _add_artifacts(self, result: dict[str, Any]) -> dict[str, Any]:
        if result.get("isError"):
            return result
        payload = result.get("structuredContent", {})
        if not isinstance(payload, Mapping):
            return result
        outputs = payload.get("outputs")
        if payload.get("schema") in {"fullbleed.mcp.compiled_render_result.v1", "fullbleed.mcp.vdp_result.v1"}:
            outputs = {"pdf": payload.get("output_path"), "sha256": payload.get("sha256")}
        if not isinstance(outputs, Mapping):
            return result
        paths: dict[str, str | None] = {}
        if isinstance(outputs.get("pdf"), str):
            paths[outputs["pdf"]] = outputs.get("sha256")
        images = outputs.get("image_paths", [])
        hashes = outputs.get("image_sha256") or []
        if isinstance(images, list):
            for index, path in enumerate(images):
                if isinstance(path, str):
                    paths.setdefault(path, hashes[index] if isinstance(hashes, list) and index < len(hashes) else None)
        links = []
        skipped = len(paths) > MAX_RESOURCES
        for raw, expected_sha256 in list(paths.items())[:MAX_RESOURCES]:
            try:
                links.append(self._register(raw, expected_sha256))
            except (OSError, ValueError):
                # A delivery issue must not turn a successful render into an error.
                skipped = True
        if self._resource_links:
            result["content"].extend(links)
        elif links:
            result["content"].append({"type": "text", "text":
                "Generated PDF and PNG outputs are available through resources/list and resources/read."})
        if skipped:
            result["content"].append({"type": "text", "text":
                f"Some outputs could not be exposed as resources. Resources are limited to {MAX_RESOURCE_BYTES} bytes each "
                f"and {MAX_RESOURCES} artifacts per session. The original output paths remain in structuredContent."})
        return result

    def _list_resources(self, params: Mapping[str, Any]) -> dict[str, Any]:
        cursor = params.get("cursor")
        start = 0
        if cursor is not None:
            if not isinstance(cursor, str):
                raise RpcError(-32602, "cursor must be a string")
            try:
                revision, offset = cursor.split(":")
                start = int(offset)
            except (ValueError, TypeError):
                raise RpcError(-32602, "Invalid resource cursor") from None
            if revision != self._resource_revision or start < 0 or start >= len(self._resources):
                raise RpcError(-32602, "Expired or invalid resource cursor; list resources again")
        values = list(self._resources.values())
        result = {"resources": [dict(row["resource"]) for row in values[start:start + PAGE_SIZE]]}
        if start + PAGE_SIZE < len(values):
            result["nextCursor"] = f"{self._resource_revision}:{start + PAGE_SIZE}"
        return result

    def _read_resource(self, params: Mapping[str, Any]) -> dict[str, Any]:
        uri = params.get("uri")
        if not isinstance(uri, str):
            raise RpcError(-32602, "uri must be a string")
        row = self._resources.get(uri)
        if row is None:
            raise RpcError(-32002, "Resource not found in this server session")
        try:
            data = self._artifact_bytes(row["path"])
            if hashlib.sha256(data).hexdigest() != row["sha256"]:
                raise ValueError("Artifact bytes changed")
        except (OSError, ValueError):
            raise RpcError(-32002, "Artifact is unavailable or changed; generate it again") from None
        return {"contents": [{"uri": uri, "mimeType": row["resource"]["mimeType"],
                               "blob": base64.b64encode(data).decode("ascii")}]}

    def _dispatch(self, method: str, params: Mapping[str, Any]) -> dict[str, Any]:
        if method == "resources/list":
            return self._list_resources(params)
        if method == "resources/read":
            return self._read_resource(params)
        if method == "resources/templates/list":
            return {"resourceTemplates": []}
        result = super()._dispatch(method, params)
        if method == "initialize":
            result["capabilities"]["resources"] = {"subscribe": False, "listChanged": False}
            result["serverInfo"] = {**result["serverInfo"], "name": "fullbleed-mcp",
                                    "version": version("fullbleed-mcp")}
            self._resource_links = result["protocolVersion"] >= "2025-06-18"
        if method == "tools/call" and params.get("name") == "fullbleed_agent_contract" and not result.get("isError"):
            payload = result["structuredContent"]
            payload["tool_adapter"]["artifact_resources"] = resource_policy()
            payload["tool_adapter"]["adapter_version"] = version("fullbleed-mcp")
            payload["tool_adapter"]["alternate_entrypoint_scope"] = (
                "The direct core entrypoint provides engine tools; artifact resources require fullbleed-mcp."
            )
            result["content"][0]["text"] = json.dumps(payload, ensure_ascii=True)
        if method == "tools/call" and params.get("name") in GENERATING_TOOLS:
            return self._add_artifacts(result)
        return result


def serve_stdio(root: Path | str) -> None:
    """Serve the adapter using the runtime's JSON-RPC request/error handling."""
    server = FullbleedMcpServer(root)
    for raw_line in sys.stdin:
        if not raw_line.strip():
            continue
        try:
            message = json.loads(raw_line)
        except json.JSONDecodeError:
            response = {"jsonrpc": "2.0", "id": None,
                        "error": {"code": -32700, "message": "Parse error"}}
        else:
            if isinstance(message, list) and message:
                response = [item for value in message if (item := server.handle_message(value)) is not None]
                response = response or None
            else:
                response = server.handle_message(message)
        if response is not None:
            sys.stdout.write(json.dumps(response, ensure_ascii=True) + "\n")
            sys.stdout.flush()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="fullbleed-mcp")
    parser.add_argument("--root", default=".", help="Workspace that confines document file access")
    args = parser.parse_args(argv)
    serve_stdio(args.root)
    return 0
