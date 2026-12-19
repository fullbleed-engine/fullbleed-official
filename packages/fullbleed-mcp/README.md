# Fullbleed MCP

First-party, local MCP tools for Fullbleed PDF Engine. The server lets agents discover the installed engine and create, preview, inspect, verify, and compile deterministic print documents through a small structured tool surface.

<!-- mcp-name: io.github.fullbleed-engine/fullbleed-mcp -->

## Try an invoice in your editor

[Set up VS Code, Codex or Claude Code](https://docs.fullbleed.dev/guides/ai-agents/#editor-setup)
with a local server scoped to an example folder. The
[copyable invoice task](https://docs.fullbleed.dev/guides/ai-agents/#invoice-in-chat)
uses a bundled font, keeps the original, and checks the new PDF before you open it.
The first launch downloads the pinned engine and adapter with `uvx`.

## Install and run

```text
python -m pip install fullbleed-mcp
fullbleed-mcp --root .
```

Fullbleed MCP 0.2.0 requires Fullbleed 2.5.2 or newer. To update an existing
install, upgrade both the engine and the adapter:

```text
python -m pip install --upgrade fullbleed fullbleed-mcp
```

Naming both packages matters: upgrading only `fullbleed-mcp` can leave an older
compatible engine installed. The adapter and rendering engine have separate
versions; initialization reports the adapter version, while
`fullbleed_capabilities` reports the installed engine.

The initial transport is newline-delimited JSON-RPC over stdio. User-supplied document paths are confined to `--root`. The server does not require credentials, network access, a browser, system fonts, or a system PDF runtime.

For clients implementing MCPB 0.4's `uv` runtime, the optional
[desktop bundle preview](desktop/README.md) provides a document-folder picker
and locked, managed Python dependencies. Its release checks cover the unpacked
launcher and MCP file retrieval; desktop-app installation and attachment UIs
remain unverified.

The adapter delegates rendering, tool definitions, and engine discovery to the installed `fullbleed` distribution. It adds artifact resources for delivering generated files. Start with `fullbleed_capabilities` or `fullbleed_agent_contract` and trust their runtime-reported values.

Use this server for structured reports, invoices, statements, letters, forms, certificates, accessible/print-ready documents, template overlays, and VDP. Use a browser tool when the requested artifact is a screenshot or interactive state of an arbitrary live website.

## Retrieve generated PDFs and previews

The adapter exposes generated PDF and PNG files through MCP resources. A client
can retrieve their bytes through the same stdio connection without reading the
server's filesystem. This also works when that connection reaches a container
or another machine; it does not start an HTTP server or publish a download URL.

After `fullbleed_render_preview` succeeds, its `content` includes a
`resource_link` for the PDF and each available PNG preview. Pass the returned
URI unchanged to `resources/read`. The response contains a base64 `blob` and
`mimeType`. For example, using an already connected official TypeScript MCP
client:

```javascript
const result = await client.callTool({
  name: 'fullbleed_render_preview',
  arguments: { html: '<h1>Hello PDF</h1>', output_dir: 'preview' },
});
if (result.isError) throw new Error('Rendering failed');
const pdf = result.content.find(item =>
  item.type === 'resource_link' && item.mimeType === 'application/pdf');
if (!pdf) throw new Error('PDF is not available as a resource');
const { contents } = await client.readResource({ uri: pdf.uri });
const bytes = Buffer.from(contents[0].blob, 'base64');
// Save or attach these bytes using your application's file-delivery feature.
```

The original text JSON and `structuredContent` output paths are preserved.
`resources/list` also exposes the generated artifacts, with cursor pagination.
Clients using MCP 2025-06-18 or newer receive resource links; older negotiated
protocols receive a text hint and can use `resources/list` and `resources/read`.
A host still needs a UI or attachment feature to present the retrieved file.

Resources are limited to **16 MiB per file** and **128 artifacts per server
session**. Only generated PDF/PNG outputs are registered, never an arbitrary
workspace listing. The oldest entries are evicted at the limit. URIs expire
when the server exits; reads reject deleted, changed, or out-of-workspace files.
If an output cannot be exposed as a resource, rendering still succeeds and the
original local path remains available. A tool error does not register outputs.

The adapter's `fullbleed_agent_contract` response includes the enforced resource
policy under `tool_adapter.artifact_resources`. File retrieval is separate from
PDF validation or accessibility/conformance assessment.

## Direct core entrypoint

Fullbleed also exposes the engine tools directly. Use version 2.5.2 or newer
for corrected tool guidance:

```text
fullbleed mcp --root .
```

The direct entrypoint in Fullbleed 2.5.52 returns local paths and does not
implement artifact resources. Use `fullbleed-mcp` for resource delivery. The
optional distribution keeps this integration separate from `pip install fullbleed`.

## Run with Docker

The optional repository-root `Dockerfile` packages the stdio server for container
users and MCP directories. It builds the adapter from this repository and installs
the released engine pinned in `container-requirements.txt` from hash-checked Linux wheels. It does not add
Docker or other dependencies to the Python package.

From the repository root:

```text
docker build -t fullbleed-mcp:local .
docker run --rm -i --network none --mount "type=bind,source=/absolute/path/to/documents,target=/workspace" fullbleed-mcp:local
```

Replace the source path with an existing directory. The image runs as UID/GID
`10001:10001`, and document paths are relative to `/workspace`. On Linux, add
`--user "$(id -u):$(id -g)"` before the image name to write a directory owned by
your current user. Keep `-i` and omit `-t` when connecting an MCP client over stdio.

The `MCP container` workflow builds the image and exercises initialization, tool
discovery, previews, inspection, verification, and three-record VDP output. Its
smoke run disables networking, makes the image read-only, and checks that a tool
cannot read outside its document workspace. It retains the generated PDFs and
preview, independently checks their text and page counts, and rejects a blank
preview. A second check uses the official
TypeScript MCP SDK to validate tool discovery and structured results against the
running container. To run these checks locally:

```text
python -m pip install -r requirements-test.txt
python tools/smoke_mcp_stdio.py --container-image fullbleed-mcp:local --output-dir output/mcp-smoke --json
python tools/verify_mcp_artifacts.py output/mcp-smoke
npm ci --ignore-scripts --no-audit --no-fund --prefix tools/mcp-client-smoke
node tools/mcp-client-smoke/smoke.mjs --container-image fullbleed-mcp:local
```

Choose a new `--output-dir` for each run. The smoke check refuses to overwrite
an existing directory. Omitting the option uses a temporary workspace.

`container-requirements.txt` pins the released engine used by this distribution.
Update its version and wheel hashes when intentionally moving the container to a
new engine release. `glama.json` identifies the maintainer for the Glama directory;
it does not imply that a directory has approved or scored the server.

## Registry metadata

`server.json` is generated from this package's `[tool.fullbleed-mcp.registry]` metadata:

```text
python tools/generate_mcp_server_json.py --check --json
```

Publish the PyPI distribution before submitting `server.json`; the official registry verifies the matching `mcp-name` marker above from the PyPI long description. Registry publication is prepared in `.github/workflows/publish-mcp.yml` and uses the `io.github.fullbleed-engine/fullbleed-mcp` namespace.
