# Make a PDF in bare WebAssembly

Give the module a name and get a 4 × 3 inch workshop badge back. The Rust guest embeds a font and compiles the HTML and CSS once per instance. It wraps each new name as plain text, checks for missing glyphs and returns PDF bytes. The JavaScript host copies the result before the next render.

This example uses the engine in this checkout. It builds a core WebAssembly module with no imports. It needs no WASI configuration, browser DOM, clock, filesystem or font service at runtime.

## Try it from a checkout

Use stable Rust and Node.js 22 or later. From the repository root, run the following commands with Cargo's default target directory.

```sh
rustup target add wasm32-unknown-unknown
cd examples/wasm
cargo build --release --lib --target wasm32-unknown-unknown
node render.mjs target/wasm32-unknown-unknown/release/fullbleed_badge.wasm "Zoë García" badge.pdf
```

Open `badge.pdf`. The command leaves an existing output file untouched. Choose a different path to keep multiple badges.

Edit the template and the page size in [lib.rs](lib.rs), then rebuild. The print artwork and the Noto Sans font are compiled into the module. See the [bundled font notices](../../THIRD_PARTY_LICENSES.md) for redistribution details. Choose a font covering your names and check your longest labels at the intended print size.

## Reuse it in a web worker

Serve [badge.mjs](badge.mjs) and the compiled `fullbleed_badge.wasm` beside your module worker. Serve the latter as `application/wasm`. Load the module once before accepting requests.

```js
import { createBadgeRenderer } from './badge.mjs';

const module = await WebAssembly.compileStreaming(fetch('./fullbleed_badge.wasm'));
const render = createBadgeRenderer(module);

self.onmessage = ({ data }) => {
  try {
    const pdf = render(data);
    self.postMessage(pdf, [pdf.buffer]);
  } catch (error) {
    self.postMessage({ error: error.message });
  }
};
self.postMessage('ready');
```

Send a short name after receiving `ready`. A successful reply is a `Uint8Array` you can put in a `Blob` with type `application/pdf`. The worker fetches static code at startup. Rendering a name needs no network request.

## Bring your own host

For Rust inside another guest, start with `badge` in [lib.rs](lib.rs). Supply your own host bindings. A component-model runtime needs a component implementing its own interface. The sample exports a core module for JavaScript.

- Register fonts and images as bytes. Use in-memory rendering and previews.
- Bare WebAssembly uses one thread. Diagnostics that normally measure elapsed time report zero. The engine rejects time-budgeted lazy layout and `PdfTimestamp::current()`. Set an explicit timestamp if needed.
- Set host limits for your workload. This example accepts a short text field and a fixed template. It does not execute arbitrary templates supplied by visitors.

## Check the output

From this directory, build the guest and its companion checks. Give the native program an empty output directory.

```sh
mkdir checks
cargo run --release --example verify -- checks
cargo build --release --target wasm32-unknown-unknown --lib --example verify
node verify.mjs target/wasm32-unknown-unknown/release checks
```

The check compares two badge PDFs byte for byte against native Rust, inspects the import tables and tests repeated calls, invalid input, a missing glyph and recovery. The companion also exercises a dated PDF, serial and parallel batch writers, previews, missing assets and cancellation.

## Run under resource limits

[limits.py](limits.py) is a second host. It runs the same module in Wasmtime with 32 MiB of linear memory and one billion fuel units per fresh instance. Run it after the native check above. The optional dependency belongs to this host only.

```sh
python -m pip install wasmtime==50.0.1
python limits.py target/wasm32-unknown-unknown/release/fullbleed_badge.wasm checks
```

Both PDFs must match the native files. The printed numbers describe this module and runtime configuration. Fuel measures work in the guest. Measure wall time and host memory separately. A component adapter and your own documents need separate measurements.
