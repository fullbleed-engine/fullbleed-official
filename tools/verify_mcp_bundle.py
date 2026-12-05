"""Verify an unpacked MCPB through its exact launcher and independently read its PDF."""
from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path
import argparse
import json
import os
import shutil
import subprocess
import tomllib
import zipfile

from pypdf import PdfReader

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "packages/fullbleed-mcp/desktop"
NAMES = {"manifest.json", "pyproject.toml", "uv.lock", "server.py", "README.md", "fullbleed-print-mark.png", "LICENSE"}


def verify(bundle, output, node, uv, tooling):
    bundle, output = bundle.resolve(strict=True), output.resolve()
    assert bundle.stat().st_size < 128 * 1024
    output.mkdir(parents=True, exist_ok=True)
    assert not any(output.iterdir()), "Choose a new verification directory"
    unpacked = output / "unpacked bundle"
    unpacked.mkdir()
    with zipfile.ZipFile(bundle) as archive:
        assert archive.testzip() is None and set(archive.namelist()) == NAMES
        assert len(archive.infolist()) == len(NAMES)
        assert sum(info.file_size for info in archive.infolist()) < 256 * 1024
        for name in sorted(NAMES):
            data = archive.read(name)
            source = SOURCE.parent / "LICENSE" if name == "LICENSE" else SOURCE / name
            expected = source.read_bytes() if source.suffix == ".png" else source.read_text(encoding="utf-8").encode("utf-8")
            assert data == expected, name
            (unpacked / name).write_bytes(data)
    manifest = json.loads((unpacked / "manifest.json").read_bytes())
    project = tomllib.loads((unpacked / "pyproject.toml").read_text(encoding="utf-8"))
    dependencies = dict(item.split("==", 1) for item in project["project"]["dependencies"])
    tooling = tooling.resolve(strict=True)
    for name, version in [("@anthropic-ai/mcpb", "2.1.2"), ("@modelcontextprotocol/sdk", "1.31.0")]:
        assert json.loads((tooling / "node_modules" / name / "package.json").read_bytes())["version"] == version
    script = tooling / "smoke.mjs"
    assert script.read_bytes() == (ROOT / "tools/mcp-bundle/smoke.mjs").read_bytes()
    env = {**os.environ, "UV_CACHE_DIR": str(output / "uv-cache"),
           "UV_PYTHON_INSTALL_DIR": str(output / "managed-python"),
           "UV_PROJECT_ENVIRONMENT": str(output / "environment"),
           "UV_NO_PROGRESS": "1", "UV_LINK_MODE": "copy", "UV_NO_BUILD": "1"}

    def run(name, command, timeout=300):
        result = subprocess.run(list(map(str, command)), cwd=output, env=env, capture_output=True,
                                text=True, encoding="utf-8", timeout=timeout)
        (output / (name + ".log")).write_text(result.stdout + result.stderr, encoding="utf-8")
        if result.returncode:
            print((result.stdout + result.stderr)[-6000:])
            raise RuntimeError(f"{name} failed with exit {result.returncode}")
        return result.stdout

    uv_version = run("uv-version", [uv, "--version"], 30).strip()
    run("manifest-validation", [node, tooling / "node_modules/@anthropic-ai/mcpb/dist/cli/cli.js", "validate", unpacked / "manifest.json"], 30)
    run("sdk", [node, script, unpacked, output / "sdk", uv])
    sdk = json.loads((output / "sdk/verification.json").read_bytes())
    assert sdk["ok"] and sdk["adapter"] == manifest["version"]
    assert not (output / "sdk/outside-workspace").exists()
    assert not list(unpacked.glob("*.pdf"))
    runtime_probe = output / "runtime_probe.py"
    runtime_probe.write_text(
        "import importlib.metadata, json, platform, sys\n"
        "print(json.dumps({'versions': {name: importlib.metadata.version(name) for name in ['fullbleed', 'fullbleed-mcp']}, "
        "'python': platform.python_version(), 'platform': sys.platform, 'machine': platform.machine(), 'base': sys.base_prefix}))\n",
        encoding="utf-8")
    python = output / "environment" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    runtime = json.loads(run("runtime", [python, "-I", runtime_probe], 30))
    assert runtime["versions"] == dependencies
    assert runtime["python"].startswith("3.12.")
    assert Path(runtime.pop("base")).resolve(strict=True).is_relative_to((output / "managed-python").resolve(strict=True))
    pdf_path = output / "sdk/received/invoice.pdf"
    reader = PdfReader(pdf_path)
    assert len(reader.pages) == 1
    text = reader.pages[0].extract_text()
    assert "INV-1042" in text and "1,200.00" in text
    assert sha256(pdf_path.read_bytes()).hexdigest() == sdk["artifacts"][0]["sha256"]
    proof = {"schema": "fullbleed.mcp_bundle_verification.v1", "ok": True, "at": datetime.now(timezone.utc).isoformat(),
             "bundle": {"name": bundle.name, "bytes": bundle.stat().st_size, "sha256": sha256(bundle.read_bytes()).hexdigest()},
             "version": manifest["version"], "runtime": runtime, "uv": uv_version,
             "managedPythonVerified": True, "sourceFilesMatchPackedBundle": True,
             "independentPdfReader": {"name": "pypdf", "pages": 1, "expectedTextPresent": True},
             "sdk": sdk, "desktopHostUiTested": False, "nativeBuildsRun": False}
    (output / "verification.json").write_text(json.dumps(proof, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(proof))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    artifact = parser.add_mutually_exclusive_group(required=True)
    artifact.add_argument("--bundle", type=Path)
    artifact.add_argument("--bundle-dir", type=Path)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--node", default=shutil.which("node") or "node")
    parser.add_argument("--uv", default=shutil.which("uv") or "uv")
    parser.add_argument("--tooling-dir", type=Path, default=ROOT / "tools/mcp-bundle")
    args = parser.parse_args()
    if args.bundle_dir:
        candidates = list(args.bundle_dir.glob("*.mcpb"))
        if len(candidates) != 1:
            parser.error("The bundle directory must contain exactly one .mcpb file")
        args.bundle = candidates[0]
    verify(args.bundle, args.output_dir, args.node, args.uv, args.tooling_dir)
