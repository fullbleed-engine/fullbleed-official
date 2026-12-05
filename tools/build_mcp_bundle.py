"""Package only the allowlisted desktop-launcher files; never compile the engine."""
from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path
from urllib.parse import urlsplit
import argparse
import json
import re
import shutil
import subprocess
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "packages/fullbleed-mcp/desktop"
FILES = ["manifest.json", "pyproject.toml", "uv.lock", "server.py", "README.md", "fullbleed-print-mark.png"]


def build(output, node, cli):
    manifest = json.loads((SOURCE / "manifest.json").read_bytes())
    project = tomllib.loads((SOURCE / "pyproject.toml").read_text(encoding="utf-8"))
    adapter = tomllib.loads((SOURCE.parent / "pyproject.toml").read_text(encoding="utf-8"))
    lock = tomllib.loads((SOURCE / "uv.lock").read_text(encoding="utf-8"))
    version = adapter["project"]["version"]
    assert manifest["version"] == project["project"]["version"] == version
    assert manifest["manifest_version"] == "0.4" and manifest["server"]["type"] == "uv"
    assert manifest["server"]["entry_point"] == "server.py"
    assert manifest["user_config"]["workspace"]["required"] is True
    assert "default" not in manifest["user_config"]["workspace"]
    assert manifest["server"]["mcp_config"]["args"][-2:] == ["--root", "${user_config.workspace}"]
    assert {"--locked", "--no-build", "--managed-python"} <= set(manifest["server"]["mcp_config"]["args"])
    assert project["tool"]["uv"] == {"package": False, "no-build": True}
    dependencies = dict(item.split("==", 1) for item in project["project"]["dependencies"])
    assert dependencies["fullbleed-mcp"] == version and set(dependencies) == {"fullbleed", "fullbleed-mcp"}
    assert all(re.fullmatch(r"\d+\.\d+\.\d+", value) for value in dependencies.values())
    locked = {item["name"]: item for item in lock["package"]}
    assert set(locked) == {"fullbleed", "fullbleed-mcp", "fullbleed-mcp-desktop"}
    for name, expected in dependencies.items():
        package = locked[name]
        assert package["version"] == expected and package["source"] == {"registry": "https://pypi.org/simple"}
        assert package["wheels"]
        for wheel in package["wheels"]:
            url = urlsplit(wheel["url"])
            assert url.scheme == "https" and url.netloc == "files.pythonhosted.org"
            assert re.fullmatch(r"sha256:[a-f0-9]{64}", wheel["hash"])
    output = output.resolve()
    assert not output.is_relative_to(SOURCE.resolve()), "Build outside the source directory"
    output.mkdir(parents=True, exist_ok=True)
    assert not any(output.iterdir()), "Choose a new output directory"
    staging = output / "bundle-source"
    staging.mkdir()
    sources = {name: SOURCE / name for name in FILES}
    sources["LICENSE"] = SOURCE.parent / "LICENSE"
    content = {}
    for name, path in sources.items():
        assert path.is_file() and not path.is_symlink()
        data = path.read_bytes() if path.suffix == ".png" else path.read_text(encoding="utf-8").encode("utf-8")
        (staging / name).write_bytes(data)
        content[name] = {"bytes": len(data), "sha256": sha256(data).hexdigest()}
    artifact = output / f"fullbleed-mcp-{version}.mcpb"
    for command, args in [("validate", [str(staging / "manifest.json")]), ("pack", [str(staging), str(artifact)])]:
        result = subprocess.run([node, str(cli), command, *args], capture_output=True, text=True, encoding="utf-8")
        (output / (command + ".log")).write_text(result.stdout + result.stderr, encoding="utf-8")
        if result.returncode:
            raise RuntimeError(result.stdout + result.stderr)
    with zipfile.ZipFile(artifact) as archive:
        assert archive.testzip() is None
        assert set(archive.namelist()) == set(sources)
        for name, expected in content.items():
            data = archive.read(name)
            assert len(data) == expected["bytes"] and sha256(data).hexdigest() == expected["sha256"]
    assert artifact.stat().st_size < 128 * 1024, "The bundle must not contain installed runtimes or dependencies"
    proof = {"schema": "fullbleed.mcp_bundle_build.v1", "ok": True, "at": datetime.now(timezone.utc).isoformat(),
             "version": version, "dependencies": dependencies, "artifact": artifact.name,
             "bytes": artifact.stat().st_size, "sha256": sha256(artifact.read_bytes()).hexdigest(),
             "files": content, "mcpb": "2.1.2", "nativeBuildsRun": False, "signed": False,
             "desktopHostUiTested": False}
    (output / "bundle-build.json").write_text(json.dumps(proof, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(proof))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--node", default=shutil.which("node") or "node")
    parser.add_argument("--mcpb-cli", type=Path, default=ROOT / "tools/mcp-bundle/node_modules/@anthropic-ai/mcpb/dist/cli/cli.js")
    args = parser.parse_args()
    build(args.output_dir, args.node, args.mcpb_cli)
