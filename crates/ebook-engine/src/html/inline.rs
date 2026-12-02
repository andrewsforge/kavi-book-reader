//! Inline formatting and escaping shared by annotated and standalone output.

use base64::Engine as _;

use super::Visitor;
use crate::dom::{Inline, LinkKind};

impl Visitor<'_> {
    pub(super) fn lines(&mut self, lines: &[Vec<Inline>]) {
        for (i, line) in lines.iter().enumerate() {
            if self.is_cancelled() {
                return;
            }
            if i > 0 {
                self.line_break();
            }
            self.inlines(line);
        }
    }

    pub(super) fn inlines(&mut self, items: &[Inline]) {
        for inline in items {
            if self.is_cancelled() {
                return;
            }
            match inline {
                Inline::Text(text) => self.text(text),
                Inline::Emphasis(children) => self.wrap("em", children),
                Inline::Strong(children) => self.wrap("strong", children),
                Inline::Underline(children) => self.wrap("u", children),
                Inline::Strikethrough(children) => self.wrap("s", children),
                Inline::Subscript(children) => self.wrap("sub", children),
                Inline::Superscript(children) => self.wrap("sup", children),
                Inline::Code(children) => self.wrap("code", children),
                Inline::Styled { name, content } => {
                    self.start("span", name, "");
                    self.attr("class", name);
                    self.out.push('>');
                    self.inlines(content);
                    self.close("span");
                }
                Inline::Link {
                    href,
                    kind,
                    content,
                } => {
                    let note = *kind == LinkKind::Note;
                    self.start("a", if note { "note-ref" } else { "" }, "");
                    if let Some(index) = &mut self.index {
                        index.link(href, *kind);
                    }
                    self.attr("href", href);
                    if note {
                        self.attr("class", "note-ref");
                    }
                    self.out.push('>');
                    if note {
                        self.open("sup", "");
                    }
                    self.inlines(content);
                    if note {
                        self.close("sup");
                    }
                    self.close("a");
                }
                Inline::Image { href } => self.image(href, "inline-img"),
                Inline::LineBreak => self.line_break(),
            }
        }
    }

    fn wrap(&mut self, tag: &str, children: &[Inline]) {
        self.open(tag, "");
        self.inlines(children);
        self.close(tag);
    }

    fn line_break(&mut self) {
        self.start("br", "", "");
        self.out.push_str("/>");
        if let Some(index) = &mut self.index {
            index.end();
        }
    }

    pub(super) fn image(&mut self, href: &str, class: &str) {
        self.start("img", class, "");
        self.attr("class", class);
        if let Some(index) = &mut self.index {
            index.image(href);
        }
        if let Some(resolve) = self.image_url {
            if let Some(url) = resolve(href) {
                self.attr("src", &url);
            }
        } else if let Some(image) = self.doc.image(href).filter(|_| self.out.is_enabled()) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&image.data);
            self.out.push_str(" src=\"data:");
            self.out.push_str(&image.media_type);
            self.out.push_str(";base64,");
            self.out.push_str(&b64);
            self.out.push('"');
        }
        self.out.push_str(" alt=\"\"/>");
        if let Some(index) = &mut self.index {
            index.end();
        }
    }

    pub(super) fn text(&mut self, text: &str) {
        if let Some(index) = &mut self.index {
            index.text(text);
        }
        if !self.out.is_enabled() {
            return;
        }
        let mut remaining = text;
        while !remaining.is_empty() {
            if self.is_cancelled() {
                return;
            }
            let mut end = remaining.len().min(4096);
            while !remaining.is_char_boundary(end) {
                end -= 1;
            }
            if let Some(out) = self.out.as_mut() {
                escape_text(&remaining[..end], out);
            }
            remaining = &remaining[end..];
        }
    }
}

/// Escape text-node content so the parsed node reproduces every source byte.
pub(super) fn escape_text(text: &str, out: &mut String) {
    for part in text.split_inclusive('\r') {
        let raw = part.strip_suffix('\r').unwrap_or(part);
        let mut start = 0;
        for offset in memchr::memchr3_iter(b'&', b'<', b'>', raw.as_bytes()) {
            out.push_str(&raw[start..offset]);
            out.push_str(match raw.as_bytes()[offset] {
                b'&' => "&amp;",
                b'<' => "&lt;",
                _ => "&gt;",
            });
            start = offset + 1;
        }
        out.push_str(&raw[start..]);
        // Literal CR is normalized by the HTML parser, shifting byte maps.
        if raw.len() != part.len() {
            out.push_str("&#13;");
        }
    }
}
