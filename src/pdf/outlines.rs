//! PDF 1.7 §8.2.2. The root and all open items use indirect references.
//! Each input document starts a new heading stack in a combined PDF.

use super::{PdfStreamWriter, pdf_text_string};
use crate::pdf_link_geometry::Point;
use crate::pdf_links::DocumentLinks;
use std::io::{self, Write};

#[derive(Default)]
struct Children {
    first: Option<usize>,
    last: Option<usize>,
    descendants: usize,
}

struct Item {
    title: String,
    page: usize,
    point: Point,
    parent: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    children: Children,
}

#[derive(Default)]
pub(super) struct Outline {
    root: Children,
    items: Vec<Item>,
}

impl Outline {
    pub(super) fn append(&mut self, links: &DocumentLinks, first_page: usize) {
        let mut stack: Vec<(u8, usize)> = Vec::new();
        for heading in links.headings.values() {
            let Some((page, point)) = heading.destination else {
                continue;
            };
            let title = heading
                .title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if title.is_empty() {
                continue;
            }
            while stack
                .last()
                .is_some_and(|&(level, _)| level >= heading.level)
            {
                stack.pop();
            }
            let index = self.items.len();
            self.root.descendants += 1;
            for &(_, ancestor) in &stack {
                self.items[ancestor].children.descendants += 1;
            }
            let parent = stack.last().map(|&(_, id)| id);
            let siblings = match parent {
                Some(parent) => &mut self.items[parent].children,
                None => &mut self.root,
            };
            siblings.first.get_or_insert(index);
            let prev = siblings.last.replace(index);
            if let Some(prev) = prev {
                self.items[prev].next = Some(index);
            }
            self.items.push(Item {
                title,
                page: first_page + page,
                point,
                parent,
                prev,
                next: None,
                children: Children::default(),
            });
            stack.push((heading.level, index));
        }
    }
}

impl<W: Write> PdfStreamWriter<'_, W> {
    pub(super) fn write_outline(&mut self) -> io::Result<Option<usize>> {
        let outline = std::mem::take(&mut self.outline);
        if outline.items.is_empty() {
            return Ok(None);
        }
        let root = self.alloc_ids(1 + outline.items.len());
        let id = |index: usize| root + 1 + index;
        let children = |group: &Children| match (group.first, group.last) {
            (Some(first), Some(last)) => format!(
                " /First {} 0 R /Last {} 0 R /Count {}",
                id(first),
                id(last),
                group.descendants
            ),
            _ => String::new(),
        };
        self.write_object(
            root,
            &format!("<< /Type /Outlines{} >>", children(&outline.root)),
        )?;
        for (index, item) in outline.items.iter().enumerate() {
            let page = self.page_ids.get(item.page).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "missing PDF bookmark page")
            })?;
            let mut body = format!(
                "<< /Title {} /Parent {} 0 R /Dest [{page} 0 R /XYZ {:.6} {:.6} null]",
                pdf_text_string(&item.title),
                item.parent.map_or(root, id),
                item.point.x,
                item.point.y,
            );
            if let Some(prev) = item.prev {
                body.push_str(&format!(" /Prev {} 0 R", id(prev)));
            }
            if let Some(next) = item.next {
                body.push_str(&format!(" /Next {} 0 R", id(next)));
            }
            body.push_str(&children(&item.children));
            body.push_str(" >>");
            self.write_object(id(index), &body)?;
        }
        Ok(Some(root))
    }
}

#[cfg(test)]
mod tests {
    use crate::FullBleed;

    const CSS: &str = "@page{size:280pt 182pt;margin:14pt}body{margin:0} h1,h2,h3,h4,h5,h6{margin:0;font:normal 16pt/20pt Helvetica}";

    fn render(html: &str) -> String {
        let engine = FullBleed::builder().build().unwrap();
        let data = engine.render_to_buffer(html, CSS).unwrap();
        String::from_utf8_lossy(&data).into_owned()
    }

    #[test]
    fn bookmarks_are_opt_in_and_escape_titles() {
        assert!(!render("<h1>Original</h1>").contains("/Outlines"));
        let data = render(
            r#"<body data-fb-bookmarks="headings"><h2>A (B)</h2>
            <h4 data-fb-bookmark="Café">Section</h4><h1 data-fb-bookmark="">Skipped</h1></body>"#,
        );
        assert!(data.contains("/Type /Outlines"));
        assert!(data.contains(r"/Title (A \(B\)) /Parent"));
        assert!(data.contains("/Title <FEFF00430061006600E9> /Parent"));
        assert_eq!(data.matches("/Title ").count(), 2);
        assert!(!data.contains("/Annots"));
    }

    #[test]
    fn bookmarks_ignore_duplicate_paint_and_keep_continuations() {
        let heading = "Continue to the next line. ".repeat(12);
        let html = format!(
            r#"<body data-fb-bookmarks="headings">
            <div style="position:fixed"><h1>Header</h1></div>
            <h2 style="text-shadow:1pt 1pt red">Shadow</h2>
            <h3>{heading}</h3></body>"#
        );
        let data = render(&html);
        let titles = data
            .lines()
            .filter(|s| s.contains("/Title "))
            .collect::<Vec<_>>();
        assert!(data.contains("/Title (Header)"), "{titles:?}");
        assert!(data.contains("/Title (Shadow)"), "{titles:?}");
        assert!(
            data.contains(&format!("/Title ({})", heading.trim())),
            "{titles:?}"
        );
    }
}
