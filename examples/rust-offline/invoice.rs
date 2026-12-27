// SPDX-License-Identifier: MIT
//! Run from the extracted directory with cargo run --frozen --example invoice.
use fullbleed::{Asset, AssetBundle, AssetKind, FullBleed};
use std::{env, fs, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn fonts() -> Result<AssetBundle> {
    let mut bundle = AssetBundle::default();
    for name in [
        "Inter-Variable.ttf",
        "DMSerifDisplay-Regular.ttf",
        "DMSerifDisplay-Italic.ttf",
        "BebasNeue-Regular.ttf",
    ] {
        let bytes = fs::read(Path::new("assets").join(name))?;
        bundle.add(Asset::new(name.into(), AssetKind::Font, bytes, None, true));
    }
    Ok(bundle)
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let folder = args.next().unwrap_or_else(|| "northstar".into());
    let folder = Path::new(&folder);
    if args.next().is_some() {
        return Err("Pass a single output folder name.".into());
    }
    if folder.try_exists()? {
        return Err("Choose a new output folder to keep your previous invoice.".into());
    }

    let html = fs::read_to_string("assets/invoice.html")?;
    let css = fs::read_to_string("assets/invoice.css")?;
    let engine = FullBleed::builder().register_bundle(fonts()?).build()?;
    let (pdf, glyphs, document) = engine.render_with_glyph_report_and_document(&html, &css)?;
    if let Some(glyph) = glyphs.missing().first() {
        return Err(format!("Add a font for U+{:04X}.", glyph.codepoint).into());
    }
    if document.pages.len() != 1 {
        return Err("This invoice is designed for one page. Check the edited content.".into());
    }

    fs::create_dir(folder)?;
    let invoice = folder.join("invoice.pdf");
    fs::File::create_new(&invoice)?.write_all(&pdf)?;
    let pages = engine.render_finalized_pdf_image_pages(&invoice, 96)?;
    let [image] = pages.as_slice() else {
        return Err("Expected one preview page.".into());
    };
    let preview = folder.join("invoice.png");
    fs::File::create_new(&preview)?.write_all(image)?;
    println!("{}\n{}", invoice.display(), preview.display());
    Ok(())
}
