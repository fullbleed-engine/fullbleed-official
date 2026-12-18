// SPDX-License-Identifier: MIT
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { createBadgeRenderer } from './badge.mjs';

const [build, out] = process.argv.slice(2);
async function load(file) {
  const bytes = await readFile(join(build, file));
  const module = await WebAssembly.compile(bytes);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  console.log(file, bytes.length, 'bytes, zero imports');
  return module;
}

const check = await load('examples/verify.wasm');
new WebAssembly.Instance(check, {}).exports.verify();
const module = await load('fullbleed_badge.wasm');
const render = createBadgeRenderer(module);
const first = render('Mira Chen');
assert.throws(() => render('   '), /printable/);
assert.throws(() => render('A'.repeat(25)), /printable/);
assert.throws(() => render('山田'), /another font/);
assert.ok(render('W'.repeat(24)).length > 0);
const second = render('Zoë García');
assert.notDeepEqual(first, second);
assert.deepEqual(render('Mira Chen'), first);
for (const [key, bytes] of [['first', first], ['second', second]]) {
  assert.deepEqual(bytes, new Uint8Array(await readFile(join(out, key + '.pdf'))));
  await writeFile(join(out, key + '-wasm.pdf'), bytes);
}

// Exercise the raw guest boundary separately from the JS wrapper.
const { exports: guest } = new WebAssembly.Instance(module, {});
const pointer = guest.reserve_name(1);
new Uint8Array(guest.memory.buffer, pointer, 1)[0] = 255;
assert.ok(guest.render_badge() < 0);
assert.equal(guest.reserve_name(97), 0);
assert.equal(guest.result_ptr(), 0);
assert.ok(guest.render_badge() < 0);
console.log('Preview, batch, cancellation, errors, replay and two native PDF comparisons passed.');
