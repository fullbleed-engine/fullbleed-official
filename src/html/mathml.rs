//! Small presentation MathML expressions inside HTML paragraphs and display blocks.
//!
//! Compile a complete supported subtree before replacing any HTML. Unsupported
//! constructs keep the ordinary HTML path, including KaTeX's visual fallback.
use super::{
    Color, ComputedStyle, DisplayMode, ElementInfo, Flowable, FontRegistry, GlyphCoverageReport,
    LayoutItem, NodeData, NodeRef, Paragraph, Pt, Size, TextStyle, report_missing_glyphs,
    text_style_for_flow_text, vertical_align_from_style,
};
use super::{StyleResolver, element_info};
use crate::Canvas;
use std::sync::Arc;

// Coordinates are relative to the expression baseline. Positive y is down.
// Keep the paragraph's own font metrics and shaping for each unbroken token.
enum Ink {
    Text(Box<Paragraph>),
    Rule { width: Pt, height: Pt },
    Radical { width: Pt, height: Pt, stroke: Pt },
}

struct Formula {
    width: Pt,
    ascent: Pt,
    descent: Pt,
    ink: Vec<(Pt, Pt, Ink)>,
}

impl Default for Formula {
    fn default() -> Self {
        Self {
            width: Pt::ZERO,
            ascent: Pt::ZERO,
            descent: Pt::ZERO,
            ink: Vec::new(),
        }
    }
}

impl Formula {
    fn add(&mut self, other: Self, x: Pt, baseline: Pt) {
        self.width = self.width.max(x + other.width);
        self.ascent = self.ascent.max(other.ascent - baseline);
        self.descent = self.descent.max(other.descent + baseline);
        self.ink.extend(
            other
                .ink
                .into_iter()
                .map(|(dx, dy, op)| (x + dx, baseline + dy, op)),
        );
    }

    fn height(&self) -> Pt {
        self.ascent + self.descent
    }

    fn fraction(top: Self, bottom: Self, em: Pt, stroke: Pt) -> Self {
        let width = top.width.max(bottom.width) + em * 0.22;
        let axis = -em * 0.25;
        let gap = em * 0.10 + stroke / 2;
        let mut result = Self {
            width,
            ..Self::default()
        };
        let top_origin = ((width - top.width) / 2, axis - gap - top.descent);
        let bottom_origin = ((width - bottom.width) / 2, axis + gap + bottom.ascent);
        result.add(top, top_origin.0, top_origin.1);
        result.add(bottom, bottom_origin.0, bottom_origin.1);
        result.ink.push((
            Pt::ZERO,
            axis - stroke / 2,
            Ink::Rule {
                width,
                height: stroke,
            },
        ));
        result
    }

    fn scripts(mut self, sub: Option<Self>, sup: Option<Self>, em: Pt) -> Self {
        let x = self.width + em * 0.04;
        let up = (self.ascent - em * 0.32).max(em * 0.48);
        let down = (self.descent + em * 0.08).max(em * 0.28);
        // The two scripts share a column. Reserve enough space for tall
        // subexpressions, including fractions nested inside scripts.
        let extra = match (&sub, &sup) {
            (Some(lo), Some(hi)) => (lo.ascent + hi.descent + em * 0.12 - up - down).max(Pt::ZERO),
            _ => Pt::ZERO,
        };
        if let Some(s) = sub {
            self.add(s, x, down + extra / 2);
        }
        if let Some(s) = sup {
            self.add(s, x, -up - extra / 2);
        }
        self
    }

    fn limits(self, below: Option<Self>, above: Option<Self>, em: Pt) -> Self {
        let mut result = Self::default();
        let w = below
            .iter()
            .chain(&above)
            .fold(self.width, |w, s| w.max(s.width));
        let (top, bottom) = (-self.ascent, self.descent);
        let center = (w - self.width) / 2;
        result.add(self, center, Pt::ZERO);
        if let Some(s) = below {
            let origin = ((w - s.width) / 2, bottom + em * 0.07 + s.ascent);
            result.add(s, origin.0, origin.1);
        }
        if let Some(s) = above {
            let origin = ((w - s.width) / 2, top - em * 0.07 - s.descent);
            result.add(s, origin.0, origin.1);
        }
        result.width = w;
        result
    }

    fn sqrt(self, em: Pt) -> Self {
        let stroke = em * 0.055;
        let height = self.height() + em * 0.16;
        let width = self.width + em * 0.86;
        let mut result = Self {
            width,
            ascent: self.ascent + em * 0.16,
            descent: self.descent,
            ..Self::default()
        };
        result.ink.push((
            Pt::ZERO,
            -result.ascent,
            Ink::Radical {
                width,
                height,
                stroke,
            },
        ));
        result.add(self, em * 0.78, Pt::ZERO);
        result
    }
}

#[derive(Clone)]
struct Equation {
    body: Arc<Formula>,
    color: Color,
    display: bool,
    visible: bool,
    replacement: Arc<str>,
}

impl Flowable for Equation {
    fn wrap(&self, avail_width: Pt, _: Pt) -> Size {
        Size {
            width: if self.display {
                avail_width.max(self.body.width)
            } else {
                self.body.width
            },
            height: self.body.height(),
        }
    }

    fn intrinsic_width(&self) -> Option<Pt> {
        Some(self.body.width)
    }

    fn first_baseline(&self, _: Pt) -> Option<Pt> {
        Some(self.body.ascent)
    }

    fn split(&self, _: Pt, _: Pt) -> Option<(Box<dyn Flowable>, Box<dyn Flowable>)> {
        None
    }

    fn draw(&self, canvas: &mut Canvas, x: Pt, y: Pt, avail_width: Pt, _: Pt) {
        if !self.visible {
            return;
        }
        let left = if self.display {
            x + (avail_width - self.body.width).max(Pt::ZERO) / 2
        } else {
            x
        };
        let baseline = y + self.body.ascent;
        canvas.save_state();
        canvas.begin_tag_actual_text("Formula", self.replacement.as_ref());
        canvas.set_stroke_color(self.color);
        for (dx, dy, op) in &self.body.ink {
            let x = left + *dx;
            let y = baseline + *dy;
            match op {
                Ink::Text(p) => p.draw(canvas, x, y, self.body.width, self.body.height()),
                Ink::Rule { width, height } => {
                    canvas.set_fill_color(self.color);
                    canvas.draw_rect(x, y, *width, *height);
                    canvas.fill();
                }
                Ink::Radical {
                    width,
                    height,
                    stroke,
                } => {
                    let h = *height - *stroke;
                    let hook = *stroke * 12;
                    let y = y + *stroke / 2;
                    canvas.set_line_width(*stroke);
                    canvas.move_to(x + hook * 0.05, y + h * 0.57);
                    canvas.line_to(x + hook * 0.24, y + h * 0.50);
                    canvas.line_to(x + hook * 0.47, y + h);
                    canvas.line_to(x + hook, y);
                    canvas.line_to(x + *width, y);
                    canvas.stroke();
                }
            }
        }
        canvas.end_tag();
        canvas.restore_state();
    }
}

fn tag(node: &NodeRef) -> &str {
    node.as_element().map_or("", |el| el.name.local.as_ref())
}

fn attr(node: &NodeRef, key: &str) -> Option<String> {
    node.as_element()?
        .attributes
        .borrow()
        .get(key)
        .map(str::to_owned)
}

fn class(node: &NodeRef, name: &str) -> bool {
    attr(node, "class").is_some_and(|v| v.split_ascii_whitespace().any(|c| c == name))
}

// Only element children, formatting whitespace and comments are permitted in
// structural nodes. A stray text node must never be absorbed into a formula.
fn children(node: &NodeRef) -> Option<Vec<NodeRef>> {
    let mut elements = Vec::new();
    for child in node.children() {
        match child.data() {
            NodeData::Element(_) if elements.len() < MAX_NODES => elements.push(child),
            NodeData::Comment(_) => (),
            NodeData::Text(t) if t.borrow().trim().is_empty() => (),
            _ => return None,
        }
    }
    Some(elements)
}

// KaTeX's default htmlAndMathml output includes two representations. Only
// replace a complete pair, never unrelated siblings inside an author's span.
fn katex_math(node: &NodeRef) -> Option<NodeRef> {
    let parts = children(node)?;
    let [semantic, visual] = parts.as_slice() else {
        return None;
    };
    if tag(semantic) != "span"
        || !class(semantic, "katex-mathml")
        || tag(visual) != "span"
        || !class(visual, "katex-html")
        || attr(visual, "aria-hidden").as_deref() != Some("true")
    {
        return None;
    }
    let content = children(semantic)?;
    let [math] = content.as_slice() else {
        return None;
    };
    (tag(math) == "math").then(|| math.clone())
}

const MAX_NODES: usize = 2048;
struct Builder<'a> {
    style: &'a TextStyle,
    fonts: Option<&'a Arc<FontRegistry>>,
    nodes: usize,
    remaining_bytes: usize,
    // Only charge glyph diagnostics after a successful layout. A rejected
    // subtree falls back to the regular HTML walker and is reported there.
    tokens: Vec<(String, TextStyle)>,
}

#[derive(Clone, Copy)]
struct Level {
    em: Pt,
    display: bool,
}

impl Level {
    fn script(self, base: Pt) -> Self {
        Self {
            em: (self.em * 0.72).max(base * 0.5),
            display: false,
        }
    }
}

fn dimension(value: &str, em: Pt) -> Option<Pt> {
    if value == "0" {
        return Some(Pt::ZERO);
    }
    for (unit, scale) in [
        ("em", em),
        ("ex", em * 0.5),
        ("pt", Pt::from_f32(1.0)),
        ("px", Pt::from_f32(0.75)),
    ] {
        if let Some(n) = value.strip_suffix(unit) {
            let n = n.parse::<f32>().ok()?;
            return (0.0..=100.0).contains(&n).then(|| scale * n);
        }
    }
    None
}

impl Builder<'_> {
    fn token(&mut self, node: &NodeRef, level: Level) -> Option<Formula> {
        let mut text = String::new();
        for child in node.children() {
            match child.data() {
                NodeData::Text(t) => {
                    let chunk = t.borrow();
                    self.remaining_bytes = self.remaining_bytes.checked_sub(chunk.len())?;
                    text.push_str(&chunk);
                }
                NodeData::Comment(_) => (),
                _ => return None,
            }
        }
        let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
        if text.is_empty() {
            return Some(Formula::default());
        }
        if text.contains(['\n', '\r']) {
            return None;
        }
        let op = tag(node) == "mo";
        let large = op && level.display && matches!(text, "∑" | "∏" | "∫" | "∬" | "∮" | "⋃" | "⋂");
        let mut style = self.style.clone();
        style.font_size = if large { level.em * 1.42 } else { level.em };
        style.line_height = style.font_size * 1.12;
        style.line_height_is_auto = false;
        style.css_pixel_snap_metrics = false;
        let variable = tag(node) == "mi" && text.chars().count() == 1;
        if matches!(attr(node, "mathvariant").as_deref(), Some("italic"))
            || (variable && attr(node, "mathvariant").is_none())
        {
            style.font_style = crate::style::FontStyleMode::Italic;
            style.font_face_satisfies_style = false;
        }
        let p = Paragraph::new(text)
            .with_style(style.clone())
            .with_font_registry(self.fonts.cloned())
            .with_whitespace(true, true);
        let width = p.intrinsic_width()?;
        let height = p.wrap(width, Pt::from_f32(10000.0)).height;
        let ascent = p.first_baseline(width)?;
        let pad = if op
            && matches!(
                text,
                "+" | "−"
                    | "-"
                    | "±"
                    | "="
                    | "≠"
                    | "≈"
                    | "<"
                    | ">"
                    | "≤"
                    | "≥"
                    | "×"
                    | "÷"
                    | "∈"
                    | "→"
            ) {
            level.em * 0.16
        } else {
            Pt::ZERO
        };
        self.tokens.push((text.to_owned(), style));
        Some(Formula {
            width: width + pad * 2 + if variable { level.em * 0.055 } else { Pt::ZERO },
            ascent,
            descent: (height - ascent).max(Pt::ZERO),
            ink: vec![(pad, -ascent, Ink::Text(Box::new(p)))],
        })
    }

    fn row(&mut self, kids: &[NodeRef], level: Level, depth: usize) -> Option<Formula> {
        let mut result = Formula::default();
        for item in kids {
            let child = self.layout(item, level, depth)?;
            result.add(child, result.width, Pt::ZERO);
        }
        Some(result)
    }

    fn layout(&mut self, node: &NodeRef, level: Level, depth: usize) -> Option<Formula> {
        self.nodes = self.nodes.checked_sub(1)?;
        if depth >= 48 {
            return None;
        }
        let depth = depth + 1;
        let name = tag(node);
        if matches!(name, "mi" | "mo" | "mn" | "mtext") {
            return self.token(node, level);
        }
        let nodes = children(node)?;
        let kids = nodes.as_slice();
        let em = level.em;
        let script = level.script(self.style.font_size);
        match (name, kids) {
            ("semantics", [first, rest @ ..])
                if rest
                    .iter()
                    .all(|n| matches!(tag(n), "annotation" | "annotation-xml")) =>
            {
                self.layout(first, level, depth)
            }
            ("math" | "mrow", _) => self.row(kids, level, depth),
            ("mstyle", _) => {
                let mut inner = level;
                if let Some(display) = attr(node, "displaystyle") {
                    inner.display = display.parse().ok()?;
                }
                match attr(node, "scriptlevel").as_deref() {
                    Some("0") => inner.em = self.style.font_size,
                    Some("1") => inner.em = self.style.font_size * 0.72,
                    Some("2") => inner.em = self.style.font_size * 0.5,
                    Some(_) => return None,
                    None => (),
                }
                self.row(kids, inner, depth)
            }
            ("mspace", []) => Some(Formula {
                width: dimension(&attr(node, "width")?, em)?,
                ..Formula::default()
            }),
            ("mfrac", [num, den]) if attr(node, "bevelled").as_deref() != Some("true") => {
                let stroke = match attr(node, "linethickness").as_deref() {
                    None | Some("medium") => em * 0.055,
                    Some("thin") => em * 0.035,
                    Some("thick") => em * 0.09,
                    Some(other) => dimension(other, em)?,
                };
                // A barless stack can be a binomial rather than division.
                if stroke <= Pt::ZERO {
                    return None;
                }
                let child = if level.display {
                    Level { em, display: false }
                } else {
                    script
                };
                let top = self.layout(num, child, depth)?;
                let bottom = self.layout(den, child, depth)?;
                Some(Formula::fraction(top, bottom, em, stroke))
            }
            ("msqrt", [_, ..]) => Some(self.row(kids, level, depth)?.sqrt(em)),
            ("msub" | "msup" | "munder" | "mover", [base, index]) => {
                let base = self.layout(base, level, depth)?;
                let index = self.layout(index, script, depth)?;
                Some(match name {
                    "msub" => base.scripts(Some(index), None, em),
                    "msup" => base.scripts(None, Some(index), em),
                    "munder" => base.limits(Some(index), None, em),
                    _ => base.limits(None, Some(index), em),
                })
            }
            ("msubsup" | "munderover", [base, sub, sup]) => {
                let base = self.layout(base, level, depth)?;
                let lo = self.layout(sub, script, depth)?;
                let hi = self.layout(sup, script, depth)?;
                Some(if name == "msubsup" {
                    base.scripts(Some(lo), Some(hi), em)
                } else {
                    base.limits(Some(lo), Some(hi), em)
                })
            }
            _ => None,
        }
    }
}

// Only called after layout has validated the depth, arity and token budget.
// Use the presentation, never executable source from an annotation. Brackets
// preserve grouping when a stacked fraction or script becomes a single line.
fn linear(node: &NodeRef) -> Option<String> {
    let name = tag(node);
    if matches!(name, "mi" | "mn" | "mo" | "mtext") {
        return Some(
            node.text_contents()
                .trim_matches(|c: char| c.is_ascii_whitespace())
                .to_owned(),
        );
    }
    let nodes = children(node)?;
    let operand = |item: &NodeRef| {
        let value = linear(item)?;
        Some(
            if value.chars().count() == 1 || matches!(tag(item), "mn" | "mi") {
                value
            } else {
                format!("({value})")
            },
        )
    };
    match (name, nodes.as_slice()) {
        ("semantics", [first, ..]) => linear(first),
        ("mspace", _) => Some(String::from(" ")),
        ("mfrac", [a, b]) => Some(format!("{}/{}", operand(a)?, operand(b)?)),
        ("msub" | "munder", [a, b]) => Some(format!("{}_{}", operand(a)?, operand(b)?)),
        ("msup" | "mover", [a, b]) => Some(format!("{}^{}", operand(a)?, operand(b)?)),
        ("msubsup" | "munderover", [a, b, c]) => {
            Some(format!("{}_{}^{}", operand(a)?, operand(b)?, operand(c)?))
        }
        ("math" | "mrow" | "mstyle" | "msqrt", _) => {
            let mut out = String::new();
            for item in nodes {
                out.push_str(&linear(&item)?);
            }
            Some(if name == "msqrt" {
                format!("sqrt({out})")
            } else {
                out
            })
        }
        _ => None,
    }
}

// The formula uses a single surrounding text style. If a descendant is
// hidden, let the normal HTML compiler apply its CSS instead of exposing
// that content in paint or replacement text. Only visit the validated
// presentation branch, never arbitrary annotation or fallback subtrees.
fn visible_children(
    node: &NodeRef,
    style: &ComputedStyle,
    resolver: &StyleResolver,
    ancestors: &mut Vec<ElementInfo>,
) -> bool {
    for child in node.children().filter(|item| item.as_element().is_some()) {
        if matches!(tag(&child), "annotation" | "annotation-xml")
            || (tag(node) == "span" && class(&child, "katex-html"))
        {
            continue;
        }
        let mut info = element_info(&child, resolver.has_sibling_selectors());
        let inner =
            resolver.compute_style(&info, style, attr(&child, "style").as_deref(), ancestors);
        if matches!(inner.display, DisplayMode::None)
            || !inner.visibility.paints()
            || inner.opacity <= 0.0
            || text_style_for_flow_text(&inner).transparent_text
            || inner.font_size <= Pt::ZERO
            || info.attrs.contains_key("hidden")
        {
            return false;
        }
        info.apply_computed_container_style(&inner);
        ancestors.push(info);
        let visible = visible_children(&child, &inner, resolver, ancestors);
        ancestors.pop();
        if !visible {
            return false;
        }
    }
    true
}

pub(super) fn compile(
    node: &NodeRef,
    info: &ElementInfo,
    style: &ComputedStyle,
    resolver: &StyleResolver,
    ancestors: &[ElementInfo],
    fonts: Option<&Arc<FontRegistry>>,
    mut report: Option<&mut GlyphCoverageReport>,
) -> Option<Vec<LayoutItem>> {
    let math = match info.tag.as_str() {
        "math" => node.clone(),
        "span" if info.classes.iter().any(|c| c == "katex") => katex_math(node)?,
        _ => return None,
    };
    if !matches!(
        style.writing_mode,
        crate::style::WritingModeMode::HorizontalTb
    ) || !matches!(
        style.display,
        DisplayMode::Inline | DisplayMode::InlineBlock | DisplayMode::Block
    ) {
        return None;
    }
    let display =
        attr(&math, "display").as_deref() == Some("block") || style.display == DisplayMode::Block;
    let text = text_style_for_flow_text(style);
    let mut builder = Builder {
        style: &text,
        fonts,
        nodes: MAX_NODES,
        remaining_bytes: 16384,
        tokens: Vec::new(),
    };
    let body = builder.layout(
        &math,
        Level {
            em: text.font_size,
            display,
        },
        0,
    )?;
    if body.ink.is_empty() || !visible_children(node, style, resolver, &mut ancestors.to_vec()) {
        return None;
    }
    let label = |name| attr(&math, name).filter(|v| !v.trim().is_empty() && v.len() <= 16384);
    let replacement = label("alttext")
        .or_else(|| label("aria-label"))
        .or_else(|| linear(&math))?;
    for (token, face) in &builder.tokens {
        report_missing_glyphs(report.as_deref_mut(), fonts.map(Arc::as_ref), face, token);
    }
    let flowable = Box::new(Equation {
        body: Arc::new(body),
        color: text.color,
        display,
        visible: style.visibility.paints() && !text.transparent_text,
        replacement: replacement.into(),
    }) as Box<dyn Flowable>;
    Some(vec![if display {
        LayoutItem::Block {
            flowable,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            width_spec: None,
            order: 0,
        }
    } else {
        LayoutItem::Inline {
            flowable,
            valign: vertical_align_from_style(style),
            flex_grow: 0.0,
            flex_shrink: 0.0,
            width_spec: None,
            order: 0,
        }
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supported(source: &str) -> bool {
        let doc = super::super::parse_html(source);
        let node = doc.select_first("#eq").unwrap().as_node().clone();
        let resolver = StyleResolver::new("");
        let info = element_info(&node, false);
        let style = resolver.compute_style(&info, &resolver.default_style(), None, &[]);
        compile(&node, &info, &style, &resolver, &[info.clone()], None, None).is_some()
    }

    #[test]
    fn mathml_accepts_complete_bounded_presentations_only() {
        let valid = "<mfrac><mn>1</mn><mn>2</mn></mfrac>";
        assert!(supported(&format!("<math id=eq>{valid}</math>")));
        for rejected in [
            "<mn>1<mi>x</mi></mn>",
            "<mfrac><mn>1</mn></mfrac>",
            "<mfrac linethickness='0'><mn>3</mn><mn>2</mn></mfrac>",
            "<mfrac bevelled='true'><mn>3</mn><mn>2</mn></mfrac>",
            "<mrow>don't drop this<mn>1</mn></mrow>",
            "<mtable><mtr><mtd><mn>1</mn></mtd></mtr></mtable>",
            "<semantics><mn>3</mn><mn>4</mn></semantics>",
            "<mspace width='NaNem'/><mn>1</mn>",
            "<mspace width='10000em'/><mn>1</mn>",
        ] {
            assert!(
                !supported(&format!("<math id=eq>{rejected}</math>")),
                "{rejected}"
            );
        }
        let deep = format!("{}{}{}", "<mrow>".repeat(50), valid, "</mrow>".repeat(50));
        assert!(!supported(&format!("<math id=eq>{deep}</math>")));
        let wide = "<mi>x</mi>".repeat(MAX_NODES + 1);
        assert!(!supported(&format!("<math id=eq>{wide}</math>")));
        let long = "X".repeat(16385);
        assert!(!supported(&format!(
            "<math id=eq><mtext>{long}</mtext></math>"
        )));
    }

    #[test]
    fn mathml_only_substitutes_a_complete_katex_pair() {
        let pair = r#"<span id="eq" class="katex">
            <span class="katex-mathml"><math><mn>3</mn></math></span>
            <span class="katex-html" aria-hidden="true">3</span>
        </span>"#;
        assert!(supported(pair));
        assert!(!supported(&pair.replace("true", "false")));
        assert!(!supported(&pair.replace("katex-html", "other")));
        assert!(!supported(&pair.replace(">3</span>", ">3</span>extra")));
        assert!(!supported(&pair.replace("<mn>3</mn>", "<mtable/>")));
    }
}
