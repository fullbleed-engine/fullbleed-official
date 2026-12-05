# Fullbleed desktop bundle

An optional MCPB 0.4 bundle for clients that support the `uv` runtime. Its
document-folder picker and managed dependencies replace manual Python package
installation and JSON configuration.

This is a **bundle preview**. The release checks exercise the official MCPB
configuration resolver and the unpacked launcher with the official MCP SDK.
They do not establish installation, directory approval, chat attachments, or
other UI behavior in Claude Desktop or any other desktop application.

## Install

1. Download the `.mcpb` file and `SHA256SUMS.txt` from the corresponding
   `mcp-desktop-v0.2.0` GitHub release.
2. In an MCPB 0.4 client with `uv` runtime support, choose its local-extension
   installation command and open the file. The release is unsigned; follow
   the client's review and trust controls.
3. Select an existing **Document folder** for your inputs, assets, PDFs, and
   previews. The launcher requires this selection.
4. Start the extension. Initial setup downloads managed Python 3.12 and the
   locked public `fullbleed==2.5.52` and `fullbleed-mcp==0.2.0` packages.
5. Call `fullbleed_capabilities`, then try `fullbleed_render_preview`:

```json
{
  "html": "<h1>Invoice INV-1042</h1><p>Consulting: USD 1,200.00</p>",
  "css": "@page { size: A4; margin: 20mm; } body { font: 12pt Helvetica; } h1 { color: #165c53; }",
  "output_dir": "invoice-preview"
}
```

Use the returned PDF/PNG `resource_link` URIs with `resources/read` to retrieve
base64 file bytes. Your client supplies the saving, viewing, or attachment UI.
The original JSON output paths also point into the selected document folder.
Resources allow 16 MiB per file and 128 files per server session; URIs expire
when the server stops. See the [adapter documentation](https://github.com/fullbleed-engine/fullbleed-official/tree/mcp-v0.2.0/packages/fullbleed-mcp) for the
complete retrieval contract and local-path fallback.

Rendering is local and requires no Fullbleed account or API key. Your chat
application controls which content it sends to its selected model. Package and
Python downloads require a network connection during initial setup; the
retained tests also exercise a subsequent launch using uv's offline mode.

## Requirements and troubleshooting

- Use an extension host that implements **MCPB 0.4 `uv` runtime support**.
  A client that only supports Node or traditional Python bundles cannot launch
  this bundle. The [MCPB specification](https://github.com/modelcontextprotocol/mcpb/blob/70fe3b34cd6dff1b3bba046638edc72a6467a4fb/MANIFEST.md#uv-runtime-v04)
  defines this runtime; follow your host's current installation instructions.
- If the host reports a missing document folder, choose an existing directory
  in its extension settings. Relative paths, unresolved configuration values,
  files, and missing folders are rejected before the server starts.
- If dependency setup fails, inspect the extension log and confirm the host
  can download the pinned packages and managed Python. Source builds are
  disabled; this distribution needs a compatible published engine wheel.
- A successful render does not guarantee a chat attachment. A host must read
  the returned resource and provide a file interface. Local paths remain an
  alternative when the client can access the selected document folder.
- To remove the extension, use your host's uninstall control. Keep or remove
  your document folder separately; it contains your own inputs and outputs.

## Build and verify

From the repository root, install the development-only packaging tools and
build the allowlisted bundle. This does not compile the PDF engine.

```text
npm ci --ignore-scripts --prefix tools/mcp-bundle
python tools/build_mcp_bundle.py --output-dir target/mcp-desktop
python tools/verify_mcp_bundle.py --bundle target/mcp-desktop/fullbleed-mcp-0.2.0.mcpb --output-dir target/mcp-desktop-check
```

Use a new output directory for each invocation. The verifier needs Node, uv,
and pypdf, and uses the pinned MCPB 2.1.2 and MCP SDK 1.31.0 tools. It starts
from the packed file, resolves the folder selection through the upstream MCPB
library, checks PDF/PNG retrieval and workspace errors, reconnects offline,
and independently reads the resulting PDF. It retains the launch logs and
verification JSON; `desktopHostUiTested` remains false.

The manual `MCP desktop bundle` workflow runs this verification on Linux,
Windows, and macOS. Its artifact and retained results are the release inputs.
The manifest, bundle project, and adapter versions must match. Update the
explicit engine pin and regenerate `uv.lock` deliberately when qualifying a
new engine.
