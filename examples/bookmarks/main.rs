//! Run from the checkout with `cargo run --locked --example bookmarks`.
//! Supply an optional output path to save another proof.

use fullbleed::FullBleed;
use std::fs::OpenOptions;
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "proof-sheet.pdf".into());
    let engine = FullBleed::builder().build()?;
    let pdf = engine.render_to_buffer(include_str!("guide.html"), include_str!("guide.css"))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(&pdf)?;
    println!(
        "Saved {:?}. Open the bookmarks panel in your PDF reader.",
        path
    );
    Ok(())
}
