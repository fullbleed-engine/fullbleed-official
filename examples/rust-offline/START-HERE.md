# Make a PDF invoice in Rust

The extracted folder is a complete Cargo project. It includes Fullbleed Print
0.3.1, the Fullbleed 2.5.62 library, editable HTML and CSS, four fonts and the
Rust sources for every dependency in `Cargo.lock`.

You need Rust with Cargo and a native linker already installed. We use
Rust 1.97.0. The first build compiles the renderer and can take several minutes.
Keep the hidden `.cargo` folder and run the commands from this folder, next to
`Cargo.toml`. Cargo reads `vendor/` here and `--frozen` prevents fetching packages
or updating the lockfile.

## Print the sample

```sh
cargo run --frozen --example invoice
```

Open `northstar/invoice.pdf` and `northstar/invoice.png`. The PNG shows the
saved PDF at 96 dpi. You should see a single A4 page and a USD 1,870.00 total.

## Make a second copy

Open `assets/invoice.html` and change `Maple &amp; Finch` to `Pine &amp; Finch`.
In `assets/invoice.css` change the background from `#f8f5ec` to `#ffffff`. Run

```sh
cargo run --frozen --example invoice -- revised
```

The example reads both files on each run. Open `revised/invoice.pdf` to see
the changes. Pick a new output folder for each revision. The example rejects
missing glyphs and layouts that spill onto a second page. The names, amounts
and dates are sample text. Editing a line amount does not recalculate the total.

## Use the library or the command

Read `examples/invoice.rs` to see how the example registers fonts, checks
the layout, saves PDF bytes and generates a preview. The sample uses trusted
local files. Review the inputs before substituting your own.

To print another HTML file without installing a command, try

```sh
cargo run --frozen -- examples/ride-card.html ride.pdf --preview ride-pages
```

Open `ride.pdf` or `ride-pages/page-1.png` and check the six stops. To put
`fullbleed-print` on your Cargo binary path, run `cargo install --frozen --path .`.
Use `cargo uninstall fullbleed-print` to remove that installation.

The PDF examples above use HTML. The [CLI guide](README.md) covers more
formats, including optional imports with a separate Pandoc installation.

## What's included

The CLI, invoice example and build instructions are MIT licensed. See [LICENSE](LICENSE),
[third-party notices](THIRD_PARTY_LICENSES.md) and the licenses under `vendor/`.
The Cargo source replacement applies to this project. The engine source is under `vendor/fullbleed-2.5.62/`. Leave vendored sources unchanged so
Cargo can verify their checksums.
