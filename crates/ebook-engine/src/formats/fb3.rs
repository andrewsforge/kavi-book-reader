//! FB3 parser → [`Document`].
//!
//! FB3 is a zip/OPC container (like EPUB, but on the `FictionBook3` schema):
//! `_rels/.rels` → `Book` → `fb3/description.xml`; its `.rels` → `body` →
//! `fb3/body.xml` (namespace `.../FictionBook3/body`). The body tags are a mix
//! of FB2 (`section`/`p`/`title`) and HTML (`strong`/`em`/`underline`/`ul`/`img`).
//! Images and relations go through relationships (`_rels/*.rels`), not xlink.

use std::collections::HashMap;

use roxmltree::Node;

use crate::container::{self, Container};
use crate::dom::{Block, Document, Image, Inline, LinkKind, Section};

const REL_BOOK: &str = "http://www.fictionbook.org/FictionBook3/relationships/Book";
const REL_BODY: &str = "http://www.fictionbook.org/FictionBook3/relationships/body";

#[derive(Debug)]
pub enum Fb3Error {
    Zip(zip::result::ZipError),
    Format(&'static str),
}

impl std::fmt::Display for Fb3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "zip: {e}"),
            Self::Format(s) => write!(f, "FB3 format: {s}"),
        }
    }
}
impl std::error::Error for Fb3Error {}
impl From<zip::result::ZipError> for Fb3Error {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e)
    }
}

impl From<std::io::Error> for Fb3Error {
    fn from(error: std::io::Error) -> Self {
        Self::Zip(error.into())
    }
}

/// Parse an FB3 (raw bytes) into the document model.
///
/// # Errors
///
/// Returns an error if the FB3 container is corrupt or mandatory parts of the book are missing.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn parse(bytes: &[u8]) -> Result<Document, Fb3Error> {
    parse_container(&Container::open(bytes)?)
}

/// Parse using the already indexed ZIP container, preserving relationship order.
///
/// # Errors
/// Propagates requested member read errors and the existing FB3 format failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(crate) fn parse_container(c: &Container) -> Result<Document, Fb3Error> {
    c.check_cancelled()?;
    // _rels/.rels → path to the description.
    let root_rels = c
        .read_str("_rels/.rels")?
        .ok_or(Fb3Error::Format("no _rels/.rels"))?;
    let desc_path = rel_target_by_type(&root_rels, REL_BOOK)
        .map(|t| container::resolve("", &t))
        .filter(|p| c.contains(p))
        .unwrap_or_else(|| "fb3/description.xml".to_string());
    let desc_dir = container::dir_of(&desc_path);

    // description.xml.rels → path to the body.
    let desc_rels = format!("{}/_rels/{}.rels", desc_dir, basename(&desc_path));
    let body_path = c
        .read_str(&desc_rels)?
        .and_then(|x| rel_target_by_type(&x, REL_BODY))
        .map(|t| container::resolve(&desc_dir, &t))
        .filter(|p| c.contains(p))
        .unwrap_or_else(|| format!("{desc_dir}/body.xml"));
    let body_dir = container::dir_of(&body_path);

    let mut doc = Document::default();

    // Metadata: title from the description, authors from OPC core (if present).
    if let Some(desc_xml) = c.read_str(&desc_path)? {
        doc.meta.title = description_title(&desc_xml);
    }

    // Image map: rId → path inside the container (from body.xml.rels).
    let body_rels = format!("{}/_rels/{}.rels", body_dir, basename(&body_path));
    let img_map: HashMap<String, String> = c
        .read_str(&body_rels)?
        .map(|x| {
            rels_id_target(&x)
                .into_iter()
                .map(|(id, target)| (id, container::resolve(&body_dir, &target)))
                .collect()
        })
        .unwrap_or_default();
    for path in img_map.values() {
        if let Some(data) = c.read(path)? {
            let media = guess_media(path);
            doc.images.insert(
                path.clone(),
                Image {
                    media_type: media,
                    data: data.to_vec(),
                },
            );
        }
    }

    // The book body.
    let body_xml = c
        .read_str(&body_path)?
        .ok_or(Fb3Error::Format("no body.xml"))?;
    let xdoc = roxmltree::Document::parse(&body_xml)
        .map_err(|_| Fb3Error::Format("body.xml is not XML"))?;
    let root = xdoc.root_element(); // <fb3-body>
    for child in elements(root) {
        c.check_cancelled()?;
        match local(child) {
            "title" => {
                if doc.meta.title.is_none() {
                    doc.meta.title = Some(lines_text(&parse_lines(child)));
                }
            }
            "section" => doc
                .body
                .push(Block::Section(parse_section(child, &img_map))),
            _ => {}
        }
    }

    c.check_cancelled()?;
    Ok(doc)
}

// ───────────────────────────── relationships ─────────────────────────────

fn rel_target_by_type(xml: &str, rel_type: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants()
        .find(|n| {
            n.is_element() && local(*n) == "Relationship" && attr(*n, "Type") == Some(rel_type)
        })
        .and_then(|n| attr(n, "Target"))
        .map(str::to_string)
}

fn rels_id_target(xml: &str) -> Vec<(String, String)> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    doc.descendants()
        .filter(|n| n.is_element() && local(*n) == "Relationship")
        .filter_map(|n| Some((attr(n, "Id")?.to_string(), attr(n, "Target")?.to_string())))
        .collect()
}

fn description_title(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    // <fb3-description><title><main>...</main></title>
    let title = doc
        .descendants()
        .find(|n| n.is_element() && local(*n) == "main")
        .and_then(|n| text_of(n));
    title
}

// ───────────────────────────── body → dom ─────────────────────────────

fn parse_section(node: Node, img: &HashMap<String, String>) -> Section {
    let mut s = Section {
        id: attr(node, "id").map(str::to_string),
        ..Default::default()
    };
    for c in elements(node) {
        match local(c) {
            "title" => s.title = parse_lines(c),
            "subtitle" => s.children.push(Block::Subtitle(parse_inlines(c, img))),
            "section" => s.children.push(Block::Section(parse_section(c, img))),
            "p" => s.children.push(Block::Paragraph(parse_inlines(c, img))),
            "empty-line" => s.children.push(Block::EmptyLine),
            "ul" | "ol" => {
                for li in elements(c).filter(|n| local(*n) == "li") {
                    s.children.push(Block::Paragraph(parse_inlines(li, img)));
                }
            }
            "img" => {
                if let Some(href) = image_href(c, img) {
                    s.children.push(Block::Image { href });
                }
            }
            _ => {}
        }
    }
    s
}

fn parse_lines(node: Node) -> Vec<Vec<Inline>> {
    elements(node)
        .filter(|n| local(*n) == "p")
        .map(|p| parse_inlines(p, &HashMap::new()))
        .collect()
}

fn parse_inlines(node: Node, img: &HashMap<String, String>) -> Vec<Inline> {
    let mut out = Vec::new();
    for c in node.children() {
        if c.is_text() {
            if let Some(t) = c.text() {
                out.push(Inline::Text(t.to_string()));
            }
        } else if c.is_element() {
            match local(c) {
                "strong" => out.push(Inline::Strong(parse_inlines(c, img))),
                "em" | "emphasis" => out.push(Inline::Emphasis(parse_inlines(c, img))),
                "underline" => out.push(Inline::Underline(parse_inlines(c, img))),
                "strikethrough" => out.push(Inline::Strikethrough(parse_inlines(c, img))),
                "sub" => out.push(Inline::Subscript(parse_inlines(c, img))),
                "sup" => out.push(Inline::Superscript(parse_inlines(c, img))),
                "code" => out.push(Inline::Code(parse_inlines(c, img))),
                "a" => {
                    let href = attr(c, "href").unwrap_or_default().to_string();
                    out.push(Inline::Link {
                        kind: if href.starts_with('#') {
                            LinkKind::Internal
                        } else {
                            LinkKind::External
                        },
                        href,
                        content: parse_inlines(c, img),
                    });
                }
                "img" => {
                    if let Some(href) = image_href(c, img) {
                        out.push(Inline::Image { href });
                    }
                }
                // ul/ol inside p and the rest — take as nested text.
                _ => out.extend(parse_inlines(c, img)),
            }
        }
    }
    out
}

/// Resolve an image reference: `src`/`id` is an rId from body.xml.rels.
fn image_href(node: Node, img: &HashMap<String, String>) -> Option<String> {
    let key = attr(node, "src")
        .or_else(|| attr(node, "href"))
        .or_else(|| attr(node, "id"))?;
    Some(img.get(key).cloned().unwrap_or_else(|| key.to_string()))
}

// ─────────────────────────────── helpers ───────────────────────────────

fn local<'a>(node: Node<'a, 'a>) -> &'a str {
    node.tag_name().name()
}

fn attr<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

fn text_of(node: Node) -> Option<String> {
    let s: String = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|d| d.text())
        .collect::<String>()
        .trim()
        .to_string();
    (!s.is_empty()).then_some(s)
}

fn lines_text(lines: &[Vec<Inline>]) -> String {
    lines
        .iter()
        .map(|l| {
            l.iter()
                .filter_map(|i| match i {
                    Inline::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn basename(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

fn guess_media(path: &str) -> String {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
    .to_string()
}
