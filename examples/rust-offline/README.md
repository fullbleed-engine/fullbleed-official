# Print an invoice in Rust with Cargo offline

[Read the Rust example](invoice.rs) · [Try the edits](START-HERE.md) · [View the sample PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/invoice.pdf)

The project prints a one-page Northstar invoice and turns the saved PDF into
a PNG. Change the customer and paper color in HTML and CSS and print a second
copy. You can also build the [standalone command](../../packages/fullbleed-print/)
from the same project.

## Get the project

See the [source downloads](https://docs.fullbleed.dev/guides/html-to-pdf-cli/#build-from-source).
You can also assemble the ZIP from the root of this repository with Python 3.11+
and a Rust toolchain. This step uses Cargo to fetch the locked dependencies.

```sh
python examples/rust-offline/build.py dist
```

Extract the ZIP, open a terminal **inside the folder with Cargo.toml**, then run

```sh
cargo run --frozen --example invoice
```

Open `northstar/invoice.pdf` and `northstar/invoice.png`. You need a Rust toolchain
and a linker. The ZIP supplies the renderer source, fonts and every package in
the lockfile. Keep the hidden `.cargo` directory when copying the folder.

## Verify a ZIP

From the repository root, with the ZIP and its checksum file in `dist/`, run

```sh
python examples/rust-offline/verify.py dist proof
```

The verifier uses temporary directories for Cargo's home, build output and
installation. It runs the example twice to check overwrite protection, renders
a six-stop itinerary, runs the tests and installs the CLI. It compares the CLI
invoice and preview with the Rust output, changes two inputs and checks both
new files. The [workflow](../../.github/workflows/rust-invoice.yml) tests the
same ZIP on Linux, macOS and Windows.
