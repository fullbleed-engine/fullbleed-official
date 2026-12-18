// SPDX-License-Identifier: MIT
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { WASI } from 'node:wasi';

const [modulePath, directory, ...tableArgs] = process.argv.slice(2);
if (!modulePath || !directory) throw new Error('Usage: node host.mjs module.wasm output-directory');
// Only the synthetic test directory is exposed to this probe. Deliberately ask
// for more than one thread: this host cannot satisfy that configuration.
const wasi = new WASI({ version: 'preview1', returnOnExit: true,
  args: ['compiled-reflow-probe', ...tableArgs], env: { FULLBLEED_THREADS: '8', RAYON_NUM_THREADS: '8' },
  preopens: { '.': resolve(directory) },
});
const module = await WebAssembly.compile(await readFile(modulePath));
const imports = wasi.wasiImport;
let calls = 0;
if (tableArgs.length) {
  // Forward every call to the real WASI implementation. Count host calls,
  // not their duration, so the result is independent of machine speed.
  const clock = imports.clock_time_get;
  imports.clock_time_get = (id, precision, out) => {
    calls++;
    return clock(id, precision, out);
  };
}
const instance = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: imports });
process.exitCode = wasi.start(instance);
if (tableArgs.length) {
  await writeFile(resolve(directory, 'clock.json'), JSON.stringify({ clock_time_get: calls }));
}
