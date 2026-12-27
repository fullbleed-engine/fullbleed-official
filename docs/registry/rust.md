<!-- SPDX-License-Identifier: MIT -->
# Fullbleed for Rust

Render static HTML and CSS to PDF bytes in your Rust application. Fullbleed
handles page breaks, tables, page numbers, local fonts and vector graphics.
It runs in process without a browser, a Python interpreter or a system PDF stack.

[Rust API](https://docs.rs/fullbleed/) · [Try HTML and CSS](https://docs.fullbleed.dev/playground/) · [Download invoice and report templates](https://docs.fullbleed.dev/getting-started/rust/#render-a-designed-invoice-or-report)

## Write your first PDF

With Rust 1.85 or newer, create a small application.

```sh
cargo new receipt
cd receipt
cargo add fullbleed
```

Replace `src/main.rs` with this complete example.

```rust
use fullbleed::FullBleed;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let html = r#"
<p class="studio">NORTHSTAR STUDIO</p>
<h1>Receipt 1042</h1>
<p>3 archival prints</p>
<p class="total">USD 48.00</p>
"#;
    let css = r#"
@page { size: 4in 3in; margin: 18pt; }
body { margin: 0; font: 12pt Helvetica; color: #173d36; }
p { margin: 4pt 0; }
.studio { border-bottom: 2pt solid #e59c31; padding-bottom: 8pt; }
h1 { font-size: 24pt; margin: 12pt 0 0; }
.total { margin-top: 16pt; padding: 10pt; background: #165348;
         color: white; font-size: 16pt; text-align: right; }
"#;
    let engine = FullBleed::builder().build()?;
    let pdf = engine.render_to_buffer(html, css)?;
    std::fs::write("receipt.pdf", pdf)?;
    Ok(())
}
```

Run `cargo run --release` and open `receipt.pdf`. The `@page` rule sets the
paper to 4 × 3 inches. Change the text in `html` or the color in `.total`
and run it again.

`render_to_buffer` gives you PDF bytes for an HTTP response or storage.
For direct file output, use `engine.render_to_file(html, css, "receipt.pdf")?`.
Pass the stylesheet as a string. The engine does not execute JavaScript
or fetch external stylesheets.

## Embed PNG logos and scans

For documents with PNGs, replace the builder line in the example with
`let engine = FullBleed::builder().reuse_png_streams(true).build()?;`.
Use the same HTML and CSS. Fullbleed can copy a validated PNG's compressed
image data directly into the PDF, saving a compression pass.

This option covers uncropped, non-interlaced 8-bit RGB and 1-, 2-, 4- or
8-bit grayscale and palette images. Palette transparency becomes a separate
mask when needed. RGB and grayscale color keys, images with an alpha channel,
16-bit samples and interlaced PNGs use the regular decoder. The option is off
by default. Compare file sizes on your own images before enabling it.

## Limit image reads to supplied bytes

For server-generated documents use `render_to_buffer_bundled_assets` for a PDF
and `render_image_pages_bundled_assets` for layout previews. Register the images
that a document may use with `FullBleedBuilder::register_bundle` or inline them
as data URIs. Both calls fail with `ASSET_FILESYSTEM_BLOCKED` on an attempted
filesystem image read. Ordinary rendering methods can read local images.
Applications still control engine configuration, output destinations and
resource limits. See the [Rust example](https://github.com/fullbleed-engine/fullbleed-official/blob/master/docs/bundled-assets.md#rust).

## Next steps

- [Register a font and render PNG previews](https://docs.fullbleed.dev/getting-started/rust/#register-fonts-and-create-previews).
- [Build a PDF download endpoint with Axum](https://docs.fullbleed.dev/guides/axum-pdf/).
- [Compile a Rust PDF module for WebAssembly](https://docs.fullbleed.dev/getting-started/rust/#make-a-pdf-in-bare-webassembly).
- [Review CSS coverage and known gaps](https://docs.fullbleed.dev/css-coverage/).

[Documentation](https://docs.fullbleed.dev/) · [Source and issues](https://github.com/fullbleed-engine/fullbleed-official) · [Support Fullbleed](https://docs.fullbleed.dev/support/) · [MIT license](https://github.com/fullbleed-engine/fullbleed-official/blob/master/LICENSE)
