// SPDX-License-Identifier: MIT
// Run the unpacked, upstream-resolved bundle with the official MCP client.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve, sep } from 'node:path';
import { promisify } from 'node:util';
import { getMcpConfigForManifest } from '@anthropic-ai/mcpb';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StdioClientTransport } from '@modelcontextprotocol/sdk/client/stdio.js';

const [extensionArg, outputArg, uv] = process.argv.slice(2);
assert.ok(extensionArg && outputArg && uv, 'Expected unpacked bundle, fresh output directory, and uv executable');
const extension = resolve(extensionArg);
const output = resolve(outputArg);
await mkdir(output, { recursive: false });
const workspace = join(output, 'documents + proof $& [synthetic]');
const received = join(output, 'received');
await mkdir(workspace);
await mkdir(received);
const manifest = JSON.parse(await readFile(join(extension, 'manifest.json'), 'utf8'));
const options = { manifest, extensionPath: extension, systemDirs: {}, pathSeparator: sep };
assert.equal(await getMcpConfigForManifest({ ...options, userConfig: {} }), undefined);
assert.equal(await getMcpConfigForManifest({ ...options, userConfig: { workspace: '' } }), undefined);
const config = await getMcpConfigForManifest({ ...options, userConfig: { workspace } });
assert.equal(config.command, 'uv');
assert.equal(config.args.at(-1), workspace);
assert.equal(config.args.at(-2), '--root');
assert.ok(config.args.includes('--no-build') && config.args.includes('--locked'));
assert.ok(config.args.every(value => !value.includes('${')));
const commonEnv = Object.fromEntries(Object.entries(process.env).filter(([, value]) => typeof value === 'string'));
const env = { ...commonEnv, ...config.env, UV_NO_PROGRESS: '1', UV_LINK_MODE: 'copy' };
const checks = ['required folder has no default launch', 'upstream resolver preserves spaces and shell metacharacters'];
const artifacts = [];
let oldUri;
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const timeout = setTimeout(() => { console.error('Bundle smoke exceeded 240 seconds'); process.exit(1); }, 240000);

async function connect(offline) {
  const client = new Client({ name: 'fullbleed-bundle-check', version: '1' });
  const transport = new StdioClientTransport({ command: uv, args: config.args, cwd: output,
    env: { ...env, ...(offline ? { UV_OFFLINE: 'true' } : {}) }, stderr: 'pipe' });
  let stderr = '';
  transport.stderr?.on('data', chunk => { stderr += chunk; });
  try {
    await client.connect(transport, { timeout: 180000 });
    assert.equal(client.getServerVersion().version, manifest.version);
    assert.deepEqual(client.getServerCapabilities().resources, { subscribe: false, listChanged: false });
    assert.equal((await client.listTools()).tools.length, 11);
    const capabilities = await client.callTool({ name: 'fullbleed_capabilities', arguments: {} });
    assert.equal(capabilities.structuredContent.schema, 'fullbleed.capabilities.v1');
    if (offline) {
      await assert.rejects(client.readResource({ uri: oldUri }), error => error.code === -32002);
      checks.push('old resource URI expires after restart');
    }
    const result = await client.callTool({ name: 'fullbleed_render_preview', arguments: {
      html: '<h1>Invoice INV-1042</h1><p>Consulting: USD 1,200.00</p>',
      css: '@page { size: A4; margin: 20mm; } body { font: 12pt Helvetica; } h1 { color: #165c53; }',
      output_dir: offline ? 'offline-preview' : 'invoice-preview',
    } });
    assert.notEqual(result.isError, true);
    const links = result.content.filter(item => item.type === 'resource_link');
    assert.deepEqual(links.map(item => item.mimeType), ['application/pdf', 'image/png']);
    for (const link of links) {
      const body = (await client.readResource({ uri: link.uri })).contents[0];
      assert.equal(body.mimeType, link.mimeType);
      const bytes = Buffer.from(body.blob, 'base64');
      assert.equal(bytes.length, link.size);
      const pdf = link.mimeType === 'application/pdf';
      const expected = pdf ? result.structuredContent.outputs.sha256 : result.structuredContent.outputs.image_sha256[0];
      assert.equal(digest(bytes), expected);
      if (pdf) assert.equal(bytes.subarray(0, 5).toString(), '%PDF-');
      else assert.deepEqual([...bytes.subarray(0, 8)], [137, 80, 78, 71, 13, 10, 26, 10]);
      if (!offline) {
        const name = pdf ? 'invoice.pdf' : 'invoice.png';
        await writeFile(join(received, name), bytes);
        artifacts.push({ name, mimeType: link.mimeType, bytes: bytes.length, sha256: digest(bytes) });
        if (pdf) oldUri = link.uri;
      } else {
        assert.equal(digest(bytes), artifacts.find(item => item.mimeType === link.mimeType).sha256);
      }
    }
    assert.deepEqual((await client.listResources()).resources.map(item => item.uri), links.map(item => item.uri));
    await assert.rejects(client.readResource({ uri: 'file:///etc/passwd' }), error => error.code === -32002);
    const escape = await client.callTool({ name: 'fullbleed_render_preview', arguments: {
      html: '<p>Boundary check</p>', output_dir: '../outside-workspace',
    } });
    assert.equal(escape.isError, true);
    await client.ping();
    checks.push(offline ? 'offline restart renders identical PDF and PNG bytes' : 'cold launch renders PDF and PNG resources');
    if (!offline) checks.push('SDK accepts tool descriptors and structured results', 'resource bytes match renderer hashes',
      'arbitrary file URI rejected', 'output workspace escape rejected', 'server recovers after errors');
  } finally {
    await client.close();
    await writeFile(join(output, offline ? 'offline-launch.log' : 'cold-launch.log'), stderr);
  }
}

try {
  await connect(false);
  await connect(true);
  const file = join(output, 'not-a-directory.txt');
  await writeFile(file, 'synthetic folder-selection control\n');
  const invalidRoots = ['.', join(output, 'missing-folder'), file, '${user_config.workspace}'];
  for (const root of invalidRoots) {
    const args = [...config.args.slice(0, -1), root];
    await assert.rejects(promisify(execFile)(uv, args, { cwd: output, env: { ...env, UV_OFFLINE: 'true' }, timeout: 30000 }),
      error => error.code === 2 && error.stdout === '' && /folder|absolute path/.test(error.stderr));
  }
  checks.push('relative, missing, file and unresolved folder selections rejected before MCP startup');
  const missingArgs = config.args.slice(0, -2);
  await assert.rejects(promisify(execFile)(uv, missingArgs, { cwd: output, env: { ...env, UV_OFFLINE: 'true' }, timeout: 30000 }),
    error => error.code === 2 && error.stdout === '' && /--root/.test(error.stderr));
  checks.push('launcher refuses a missing folder argument');
  const proof = { schema: 'fullbleed.mcp_bundle_sdk.v1', ok: true, sdk: '1.31.0', mcpb: '2.1.2',
    adapter: manifest.version, platform: process.platform, architecture: process.arch, node: process.version,
    checks, artifacts, offlineScope: 'uv dependency resolution in offline mode; no OS network sandbox was asserted',
    desktopHostUiTested: false, nativeBuildsRun: false };
  await writeFile(join(output, 'verification.json'), JSON.stringify(proof, null, 2) + '\n');
  console.log(JSON.stringify(proof));
} finally {
  clearTimeout(timeout);
}
