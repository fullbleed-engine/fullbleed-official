// SPDX-License-Identifier: MIT
//! A guest that takes one UTF-8 name and returns a print-sized badge.

use fullbleed::{Asset, AssetBundle, AssetKind, CompiledDocument, FullBleed};
use std::collections::HashMap;

const HTML: &str = r#"
    <div class="top">FIELD NOTES &nbsp; / &nbsp; 08</div>
    <div class="ticket">
        <p>PRINT WORKSHOP</p>
        <h1>{{name}}</h1>
    </div>
    <div class="bottom"><span>STUDIO A</span><span>09:30 &ndash; 16:00</span></div>
"#;
const CSS: &str = r#"
    @page { size: 4in 3in; margin: 0 }
    body, h1, p { margin: 0; font: 10pt Badge }
    .top, .bottom { padding: 10pt 16pt; letter-spacing: 1pt }
    .top {
        color: #fff; line-height: 14pt; background-color: #193648;
        background-position: right 16pt center; background-repeat: no-repeat;
        background-size: 56pt 22pt;
        background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 56 22'%3E%3Ccircle cx='11' cy='11' r='10' fill='%23ff9966'/%3E%3Ccircle cx='28' cy='11' r='10' fill='%23ffcf5d'/%3E%3Ccircle cx='45' cy='11' r='10' fill='%2377d6bb'/%3E%3C/svg%3E");
    }
    .ticket {
        padding: 14pt 16pt; background: #f9f4e8; min-height: 116pt;
        display: flex; flex-direction: column; justify-content: center;
    }
    p { color: #88432c; line-height: 16pt; letter-spacing: 1pt }
    h1 { margin-top: 6pt; color: #193648; font-size: 25pt;
         line-height: 30pt; overflow-wrap: anywhere }
    .bottom {
        display: flex; justify-content: space-between;
        background: #ff9966; color: #193648; line-height: 18pt;
    }
"#;

fn compile() -> Result<CompiledDocument, String> {
    let mut assets = AssetBundle::default();
    assets.add(Asset::new(
        "Badge".into(),
        AssetKind::Font,
        include_bytes!("../../python/fullbleed_assets/fonts/NotoSans-Regular.ttf").to_vec(),
        None,
        true,
    ));
    let engine = FullBleed::builder()
        .register_bundle(assets)
        .build()
        .map_err(|err| err.to_string())?;
    engine
        .compile_document(HTML, CSS)
        .map_err(|err| err.to_string())
}

thread_local! {
    static TEMPLATE: Result<CompiledDocument, String> = compile();
}

pub fn badge(name: &str) -> Result<Vec<u8>, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 24 || name.contains(char::is_control) {
        return Err("Use a name of 1 to 24 printable characters.".into());
    }
    // Bind plain text into the same compiled template for every name.
    let values = HashMap::from([("name".into(), vec![name.to_owned()])]);
    let (pdf, report) = TEMPLATE.with(|cached| {
        cached
            .as_ref()
            .map_err(Clone::clone)?
            .render_reflow_bindings_to_buffer_with_report(&values)
            .map_err(|err| err.to_string())
    })?;
    if report.page_count != 1
        || report.records.len() != 1
        || !report.records[0].glyph_report.is_empty()
    {
        return Err("The name does not fit one page or needs another font.".into());
    }
    Ok(pdf)
}

// Rust owns both buffers. The host copies data before the next call. A new
// reservation invalidates the old result, even if the request is rejected.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod guest {
    use std::cell::RefCell;

    thread_local! {
        static NAME: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn reserve_name(len: usize) -> *mut u8 {
        RESULT.with_borrow_mut(Vec::clear);
        NAME.with_borrow_mut(|slot| {
            *slot = (1..=96).contains(&len).then(|| vec![0; len]);
            slot.as_mut().map_or(std::ptr::null_mut(), Vec::as_mut_ptr)
        })
    }

    // Positive length for PDF bytes, negative length for a UTF-8 diagnostic.
    #[unsafe(no_mangle)]
    pub extern "C" fn render_badge() -> i32 {
        let input = NAME.take();
        let result = input
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| "Expected a UTF-8 name.".to_owned())
            .and_then(super::badge);
        let (bytes, sign) = match result {
            Ok(pdf) => (pdf, 1),
            Err(message) => (message.into_bytes(), -1),
        };
        let length = bytes.len() as i32;
        RESULT.set(bytes);
        sign * length
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn result_ptr() -> *const u8 {
        RESULT.with_borrow(|bytes| {
            if bytes.is_empty() {
                std::ptr::null()
            } else {
                bytes.as_ptr()
            }
        })
    }
}
