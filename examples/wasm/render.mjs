// SPDX-License-Identifier: MIT
import { readFile, writeFile } from 'node:fs/promises';
import { createBadgeRenderer } from './badge.mjs';

const [path, name, output] = process.argv.slice(2);
if (!path || !name || !output) throw new Error('Usage: node render.mjs module.wasm "Name" badge.pdf');
const module = await WebAssembly.compile(await readFile(path));
const render = createBadgeRenderer(module);
await writeFile(output, render(name), { flag: 'wx' });
