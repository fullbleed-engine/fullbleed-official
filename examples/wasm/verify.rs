// SPDX-License-Identifier: MIT
//! Exercise the same public API from native Rust and a bare Wasm binary.

use fullbleed::{
    AuthoringCancellationToken, AuthoringPreviewRequest, FullBleed, FullBleedError, PdfTimestamp,
    inspect_pdf_bytes,
};

const BARE: bool = cfg!(all(target_family = "wasm", target_os = "unknown"));
const HTML: &str = "<p>Receipt 42</p>";
const CSS: &str = "@page { size: 160pt 100pt; margin: 8pt } p { font: 12pt Helvetica }";

#[unsafe(no_mangle)]
pub extern "C" fn verify() {
    if BARE {
        assert!(
            PdfTimestamp::current()
                .unwrap_err()
                .to_string()
                .contains("clock")
        );
        assert!(matches!(
            FullBleed::builder().lazy_layout(true).accept_lazy_layout_cost(true).build(),
            Err(FullBleedError::InvalidConfiguration(message)) if message.contains("clock")
        ));
    } else {
        PdfTimestamp::current().unwrap();
        FullBleed::builder()
            .lazy_layout(true)
            .accept_lazy_layout_cost(true)
            .build()
            .unwrap();
    }
    let engine = FullBleed::builder()
        .document_timestamp(PdfTimestamp::from_unix_seconds(1_700_000_000).unwrap())
        .build()
        .unwrap();
    let (pdf, metrics) = engine.render_with_metrics(HTML, CSS).unwrap();
    assert_eq!(inspect_pdf_bytes(&pdf).unwrap().page_count, 1);
    assert_eq!(pdf, engine.render_to_buffer(HTML, CSS).unwrap());
    let template = engine.compile_document(HTML, CSS).unwrap();
    assert_eq!(template.render_to_buffer().unwrap(), pdf);
    if BARE {
        assert_eq!(metrics.total_render_ms, 0.0);
        assert_eq!(template.compile_time_ms(), 0.0);
    }
    let items = [HTML.to_string(), "<p>Receipt 43</p>".to_string()];
    let mut stream = Vec::new();
    engine
        .render_many_to_writer_parallel(&items, CSS, &mut stream)
        .unwrap();
    assert_eq!(inspect_pdf_bytes(&stream).unwrap().page_count, 2);
    let mut serial = Vec::new();
    engine
        .render_many_to_writer(&items, CSS, &mut serial)
        .unwrap();
    assert_eq!(serial, stream);

    let request = AuthoringPreviewRequest {
        html: HTML,
        css: CSS,
        dpi: 72,
    };
    let token = AuthoringCancellationToken::new();
    let missing = AuthoringPreviewRequest {
        html: "<img src='absent.png'>",
        ..request
    };
    let error = engine
        .render_authoring_preview_bundled_assets(missing, &token, |_| {})
        .unwrap_err();
    assert!(error.to_string().contains("ASSET_FILESYSTEM_BLOCKED"));
    let preview = engine
        .render_authoring_preview_bundled_assets(request, &token, |_| {})
        .unwrap();
    assert_eq!(preview.pdf, pdf);
    assert_eq!(
        preview.png_pages,
        engine.render_image_pages(HTML, CSS, 72).unwrap()
    );
    assert!(preview.png_pages[0].starts_with(b"\x89PNG"));
    token.cancel();
    assert!(matches!(
        engine.render_authoring_preview_bundled_assets(request, &token, |_| {}),
        Err(FullBleedError::Cancelled)
    ));
}

#[cfg(target_family = "wasm")]
fn main() {}

#[cfg(not(target_family = "wasm"))]
fn main() {
    verify();
    let folder = std::path::PathBuf::from(std::env::args_os().nth(1).expect("output directory"));
    for (file, name) in [("first", "Mira Chen"), ("second", "Zoë García")] {
        let bytes = fullbleed_badge::badge(name).unwrap();
        std::fs::write(folder.join(format!("{file}.pdf")), bytes).unwrap();
    }
}
