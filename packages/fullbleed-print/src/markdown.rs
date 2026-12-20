// SPDX-License-Identifier: MIT
//! Local images in Pandoc's HTML5 output for Markdown.
use crate::Result;
use std::path::Path;

// URL escaping from the HTML writer (including %20) is not part of the path
// on disk. Decode once, then escape again for an HTML attribute.
fn filename(attr: &str) -> Result<String> {
    let value = attr
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let mut bytes = value.bytes();
    let mut decoded = Vec::with_capacity(value.len());
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let digit = |n: u8| char::from(n).to_digit(16);
            let mut rest = bytes.clone();
            if let (Some(a), Some(b)) = (rest.next().and_then(digit), rest.next().and_then(digit)) {
                decoded.push((a * 16 + b) as u8);
                bytes = rest;
                continue;
            }
        }
        decoded.push(b);
    }
    let file = String::from_utf8(decoded).map_err(|_| "invalid UTF-8 in image path")?;
    let path = Path::new(&file);
    if file.starts_with("//")
        || file.starts_with("\\\\")
        || (file.contains(':')
            && !(cfg!(windows) && path.is_absolute() && file.as_bytes().get(1) == Some(&b':')))
    {
        return Err("Markdown images need local paths or inline image data".into());
    }
    Ok(file)
}

pub fn resolve(html: &str, limit: usize) -> Result<String> {
    // --wrap=none and -raw_html give us Pandoc-generated, double-quoted img
    // tags. This pass never processes the user's direct HTML input.
    let mut remaining = html;
    let mut out = String::with_capacity(remaining.len());
    while let Some(begin) = remaining.find("<img ") {
        let (before, image) = remaining.split_at(begin);
        let (tag, after) = image.split_once('>').ok_or("incomplete Pandoc image")?;
        let (start, attr) = tag
            .split_once(" src=\"")
            .ok_or("missing Pandoc image source")?;
        let (attr, end) = attr
            .split_once('"')
            .ok_or("incomplete Pandoc image source")?;
        out.push_str(before);
        if attr.starts_with("data:image/") {
            out.push_str(tag);
        } else {
            let path = filename(attr)?;
            if !Path::new(&path).is_file() {
                return Err(format!("cannot find Markdown image {path}").into());
            }
            out.push_str(start);
            out.push_str(" src=\"");
            out.push_str(
                &path
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;"),
            );
            out.push('"');
            out.push_str(end);
        }
        out.push('>');
        remaining = after;
        if out.len() + remaining.len() > limit {
            return Err("Markdown and CSS exceed 16 MiB".into());
        }
    }
    out.push_str(remaining);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_names_are_decoded_once() {
        assert_eq!(
            filename("caf%C3%A9%20%26%20tea.png").unwrap(),
            "café & tea.png"
        );
        assert_eq!(filename("%2520&amp;100%.png").unwrap(), "%20&100%.png");
        assert!(filename("https://example.invalid/no.png").is_err());
        assert!(filename("%2F%2Fexample.invalid/p.png").is_err());
        assert!(filename("%FF.png").is_err());
    }
}
