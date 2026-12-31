# Render HTML with images supplied in memory

Use these methods when a service accepts HTML, but the application decides
which images a document can use. Store named bytes once, then render a PDF
and a PNG preview from the same template. The two calls below restrict image
reads through layout and painting. Ordinary render methods can read local
image files.

[Edit the tram ticket](../examples/bundled_assets/tram_ticket.py) · [Open the PDF](../examples/bundled_assets/ticket.pdf)

[![Pine Ridge Tramway sample ticket with a cable car at sunrise, rider name, date, boarding time and gate](../examples/bundled_assets/ticket.png)](../examples/bundled_assets/ticket.pdf)

## Python

From the repository root, install the stable wheel with
`python -m pip install -i https://docs.fullbleed.dev/simple fullbleed==2.5.65`.
Then run
`python examples/bundled_assets/tram_ticket.py my-ticket --rider "Lee Park"`.
Use a new output directory. The example supplies an SVG, a stylesheet and
the Inter font from the Python package. The application writes the returned
PDF and PNG to that directory.

For a smaller example, pass a logo directly to `AssetBundle.add_bytes`.
The asset name is the one used in HTML. No temporary file or web server
is needed.

```python
from fullbleed import AssetBundle, PdfEngine

logo = b"""<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
  <circle cx="20" cy="20" r="18" fill="#277269"/>
</svg>"""
assets = AssetBundle()
assets.add_bytes("mark.svg", logo, "svg")
engine = PdfEngine()
engine.register_bundle(assets)

html = '<img src="mark.svg" alt="Pine Ridge"><p>Booking PR-204</p>'
css = "@page { size: 110mm 80mm; margin: 10mm }"
pdf = engine.render_pdf_bundled_assets(html, css)
previews = engine.render_image_pages_bundled_assets(html, css, dpi=96)
```

`add_bytes(name, data, kind, trusted=False)` accepts Python `bytes` and returns
an `Asset`. Use `"image"` for PNG and JPEG, `"svg"` for SVG, `"css"` for shared
styles and `"font"` for a font. The engine registers a snapshot of the bundle.
Finish setup before sharing an engine across requests.

## Rust

In a new project, run `cargo add fullbleed@=2.5.65 --features svg_raster`.
Save the example in `src/main.rs` and use `cargo run --release`.

```rust
use fullbleed::{Asset, AssetBundle, AssetKind, FullBleed, FullBleedError};

fn main() -> Result<(), FullBleedError> {
    let logo = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
        <circle cx="20" cy="20" r="18" fill="#277269"/>
    </svg>"##;
    let mut assets = AssetBundle::default();
    assets.add(Asset::new(
        "mark.svg".into(), AssetKind::Svg, logo.to_vec(), None, false,
    ));
    let engine = FullBleed::builder().register_bundle(assets).build()?;
    let html = r#"<img src="mark.svg" alt="Pine Ridge"><p>Booking PR-204</p>"#;
    let css = "@page { size: 110mm 80mm; margin: 10mm }";
    let pdf = engine.render_to_buffer_bundled_assets(html, css)?;
    let pages = engine.render_image_pages_bundled_assets(html, css, 96)?;
    assert!(pdf.starts_with(b"%PDF-"));
    assert_eq!(pages.len(), 1);
    Ok(())
}
```

## What happens when an image is missing?

If the renderer tries to fall back to a file, the call fails with
`ASSET_FILESYSTEM_BLOCKED`. In Python this raises `ValueError`. In Rust
it returns `FullBleedError::Asset`. No partial PDF or preview is returned.
Supply the missing bytes or use an inline image data URI. Keep the same
restricted method when you retry.

The policy covers image reads. It does not sandbox a document or check every
URL in the source. Unsupported markup, unused rules and ordinary hyperlinks
may never request an image. It does not validate image quality or sanitize
text, URLs or markup.

- Keep separate bundles for customers with different access. All image
  assets in the registered bundle are available to a document, including
  matches by filename. Use distinct names, even across directories.
- Keep file loading, remote fetching, engine settings, logs and output
  destinations under application control. `trusted` is metadata.
- Apply the policy on each PDF and preview call. It does not carry over to
  ordinary calls, compiled templates, batches or the CLI.
- To set a deadline and stop a worker without losing the host process, try the
  [Python print-shop example](../examples/isolated_worker/).
- Escape text inserted into templates. For arbitrary input, separately
  limit document size, memory and run time and isolate the rendering process.
