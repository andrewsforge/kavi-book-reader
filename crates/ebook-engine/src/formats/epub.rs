//! EPUB parser → [`Document`].
//!
//! EPUB is a zip container (OPC): `META-INF/container.xml` points at the OPF
//! package; the OPF holds metadata, a resource manifest and the spine (reading
//! order). Content is XHTML files that are mapped into the common [`Document`]
//! model. Each spine document becomes a section.

use std::collections::HashMap;

use roxmltree::Node;

use crate::container::{self, Container};
use crate::dom::{Author, Block, Document, Image, Inline, LinkKind, Section};

pub mod toc;

#[derive(Debug)]
pub enum EpubError {
    Zip(zip::result::ZipError),
    Xml(roxmltree::Error),
    Format(&'static str),
}

impl std::fmt::Display for EpubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "zip: {e}"),
            Self::Xml(e) => write!(f, "xml: {e}"),
            Self::Format(s) => write!(f, "EPUB format: {s}"),
        }
    }
}
impl std::error::Error for EpubError {}
impl From<zip::result::ZipError> for EpubError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e)
    }
}
impl From<std::io::Error> for EpubError {
    fn from(error: std::io::Error) -> Self {
        Self::Zip(error.into())
    }
}
impl From<roxmltree::Error> for EpubError {
    fn from(e: roxmltree::Error) -> Self {
        Self::Xml(e)
    }
}

/// Parse an EPUB (raw bytes) into the document model.
///
/// # Errors
///
/// Returns an error if the EPUB container cannot be read, the mandatory
/// `META-INF/container.xml` is missing, the OPF rootfile is not found, the OPF
/// cannot be read, or the container/OPF XML fails to parse.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn parse(bytes: &[u8]) -> Result<Document, EpubError> {
    parse_container(&Container::open(bytes)?)
}

/// Parse using the container already indexed during format detection.
///
/// # Errors
/// Propagates requested ZIP entry errors and the existing EPUB/XML failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "linear import pipeline: container → OPF → spine"
)]
pub(crate) fn parse_container(container: &Container) -> Result<Document, EpubError> {
    container.check_cancelled()?;
    let container_xml = container
        .read_str("META-INF/container.xml")?
        .ok_or(EpubError::Format("no META-INF/container.xml"))?;
    let opf_path = find_opf_path(&container_xml)?.ok_or(EpubError::Format("rootfile not found"))?;
    let opf_dir = container::dir_of(&opf_path);

    let opf_xml = container
        .read_str(&opf_path)?
        .ok_or(EpubError::Format("OPF unreadable"))?;
    let opf = parse_opf(&opf_xml)?;

    let mut doc = Document::default();

    // Images from the manifest (the key is the full path inside the container).
    for item in opf.manifest.values() {
        if item.media_type.starts_with("image/") {
            let path = toc::normalize_path(&opf_dir, &item.href);
            if let Some(data) = container.read(&path)? {
                doc.images.insert(
                    path.clone(),
                    Image {
                        media_type: item.media_type.clone(),
                        data: data.to_vec(),
                    },
                );
            }
        }
    }

    // Content in spine order: the block model (the only render path).
    let mut spine_toc = Vec::new();
    for idref in &opf.spine {
        container.check_cancelled()?;
        let Some(item) = opf.manifest.get(idref) else {
            continue;
        };
        let path = toc::normalize_path(&opf_dir, &item.href);
        let Some(xhtml) = container.read_str(&path)? else {
            continue;
        };
        let Ok(xdoc) = roxmltree::Document::parse(&xhtml) else {
            continue; // malformed XHTML (e.g. HTML entities) — skip
        };
        let Some(body) = xdoc
            .root_element()
            .descendants()
            .find(|n| n.is_element() && local(*n) == "body")
        else {
            continue;
        };

        let base_dir = container::dir_of(&path);
        let frag = u32::try_from(doc.body.len()).unwrap_or(u32::MAX);

        // Chapter sheets — as in a browser: <link rel=stylesheet> and
        // <head><style> of THIS xhtml specifically; scoped to the fragment
        // (per-fragment scoping, mirrors the crengine DocFragment stack).
        // Manifest CSS not linked by any chapter is not applied at all.
        if let Some(head) = xdoc
            .root_element()
            .children()
            .find(|n| n.is_element() && local(*n) == "head")
        {
            for n in head.children().filter(roxmltree::Node::is_element) {
                match local_lc(n).as_str() {
                    "link" => {
                        let rel = attr(n, "rel").unwrap_or_default();
                        if rel.eq_ignore_ascii_case("stylesheet") {
                            if let Some(href) = attr(n, "href") {
                                let css_path = container::resolve(&base_dir, href);
                                if let Some(css) = container.read_str(&css_path)? {
                                    doc.stylesheets.push((frag, css));
                                }
                            }
                        }
                    }
                    "style" => {
                        if let Some(css) = n.text() {
                            doc.stylesheets.push((frag, css.to_string()));
                        }
                    }
                    _ => {}
                }
            }
        }

        // dom — for the table of contents and navigation.
        let mut children = Vec::new();
        xhtml_blocks(body, &base_dir, &mut children, &mut doc.inline_styled);
        let title = children
            .iter()
            .find_map(|b| match b {
                Block::Subtitle(line) => Some(vec![line.clone()]),
                Block::Styled { inner, .. } => match &**inner {
                    Block::Subtitle(line) => Some(vec![line.clone()]),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or_default();
        // title — only for TOC seeds: children already contains a Styled
        // heading, so a non-empty Section.title would DUPLICATE the node (both in html.rs and in walk).
        doc.body.push(Block::Section(Section {
            id: Some(path.clone()),
            title: Vec::new(),
            epigraphs: Vec::new(),
            children,
        }));
        spine_toc.push(toc::SpineTocSeed::new(path.clone(), title));
    }
    doc.toc = toc::build_toc(container, &opf_dir, &opf, &spine_toc)?;
    doc.meta.cover_href = resolve_cover(&opf, &opf_dir);
    doc.meta.title = opf.title;
    doc.meta.lang = opf.language;
    doc.meta.authors = opf
        .creators
        .into_iter()
        .map(|name| Author {
            first_name: Some(name),
            ..Default::default()
        })
        .collect();

    container.check_cancelled()?;
    Ok(doc)
}

/// Cover path: the item with `properties=cover-image`, otherwise `meta name=cover` → manifest.
fn resolve_cover(opf: &Opf, opf_dir: &str) -> Option<String> {
    let href = opf
        .manifest
        .values()
        .find(|it| it.properties.contains("cover-image"))
        .map(|it| it.href.clone())
        .or_else(|| {
            opf.cover_meta
                .as_ref()
                .and_then(|id| opf.manifest.get(id))
                .map(|it| it.href.clone())
        })?;
    Some(toc::normalize_path(opf_dir, &href))
}

// ───────────────────────────── OPF / container ─────────────────────────────

/// OPF package path from `META-INF/container.xml` (rootfile@full-path).
///
/// # Errors
/// [`EpubError`] if `container.xml` does not parse as XML.
pub fn find_opf_path(container_xml: &str) -> Result<Option<String>, EpubError> {
    let doc = roxmltree::Document::parse(container_xml)?;
    Ok(doc
        .descendants()
        .find(|n| n.is_element() && local(*n) == "rootfile")
        .and_then(|n| attr(n, "full-path"))
        .map(str::to_string))
}

/// Cover path from the OPF package (its XML + the directory inside the archive).
///
/// For partial EPUB cover extraction during a streaming scan of network
/// libraries. `opf_dir` is the OPF directory (used to resolve a relative href).
#[must_use]
pub fn cover_path_from_opf(opf_xml: &str, opf_dir: &str) -> Option<String> {
    let opf = parse_opf(opf_xml).ok()?;
    resolve_cover(&opf, opf_dir)
}

/// Metadata (title, authors, series+volume) from the OPF package — for a
/// streaming EPUB scan without unpacking the whole archive. The series is taken
/// from `calibre:series`.
#[must_use]
pub fn meta_from_opf(opf_xml: &str) -> Option<crate::dom::Metadata> {
    use crate::dom::{Author, Metadata, Sequence};
    let opf = parse_opf(opf_xml).ok()?;
    let authors = opf
        .creators
        .into_iter()
        .map(|c| Author {
            first_name: None,
            middle_name: None,
            last_name: None,
            nickname: Some(c),
        })
        .collect();
    let sequence = opf.series_name.map(|name| Sequence {
        name,
        number: opf.series_index,
    });
    Some(Metadata {
        title: opf.title,
        authors,
        sequence,
        ..Metadata::default()
    })
}

struct Opf {
    title: Option<String>,
    creators: Vec<String>,
    language: Option<String>,
    /// id → manifest item
    manifest: HashMap<String, ManifestItem>,
    /// reading order (idrefs)
    spine: Vec<String>,
    /// `spine@toc` for the EPUB2 NCX.
    spine_toc: Option<String>,
    /// `<meta name="cover" content="id">` — cover id (EPUB2).
    cover_meta: Option<String>,
    /// `<meta name="calibre:series">` — author series (name + volume number).
    series_name: Option<String>,
    series_index: Option<u32>,
}

struct ManifestItem {
    href: String,
    media_type: String,
    properties: String,
}

fn parse_opf(xml: &str) -> Result<Opf, EpubError> {
    let doc = roxmltree::Document::parse(xml)?;
    let pkg = doc.root_element();
    let mut opf = Opf {
        title: None,
        creators: Vec::new(),
        language: None,
        manifest: HashMap::new(),
        spine: Vec::new(),
        spine_toc: None,
        cover_meta: None,
        series_name: None,
        series_index: None,
    };

    for child in elements(pkg) {
        match local(child) {
            "metadata" => {
                for m in elements(child) {
                    match local(m) {
                        "title" => opf.title = text_of(m),
                        "creator" => {
                            if let Some(c) = text_of(m) {
                                opf.creators.push(c);
                            }
                        }
                        "language" => opf.language = text_of(m),
                        "meta" if attr(m, "name") == Some("cover") => {
                            opf.cover_meta = attr(m, "content").map(str::to_string);
                        }
                        "meta" if attr(m, "name") == Some("calibre:series") => {
                            opf.series_name = attr(m, "content").map(str::to_string);
                        }
                        "meta" if attr(m, "name") == Some("calibre:series_index") => {
                            // series_index can be fractional ("1.5") — take the integer part.
                            opf.series_index = attr(m, "content").and_then(|s| {
                                let t = s.trim();
                                t.parse::<u32>()
                                    .ok()
                                    .or_else(|| t.split('.').next().and_then(|i| i.parse().ok()))
                            });
                        }
                        _ => {}
                    }
                }
            }
            "manifest" => {
                for it in elements(child).filter(|n| local(*n) == "item") {
                    if let (Some(id), Some(href)) = (attr(it, "id"), attr(it, "href")) {
                        opf.manifest.insert(
                            id.to_string(),
                            ManifestItem {
                                href: href.to_string(),
                                media_type: attr(it, "media-type").unwrap_or("").to_string(),
                                properties: attr(it, "properties").unwrap_or("").to_string(),
                            },
                        );
                    }
                }
            }
            "spine" => {
                opf.spine_toc = attr(child, "toc").map(str::to_string);
                for ir in elements(child).filter(|n| local(*n) == "itemref") {
                    if let Some(idref) = attr(ir, "idref") {
                        opf.spine.push(idref.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(opf)
}

// ───────────────────────────── XHTML → dom ─────────────────────────────

fn xhtml_blocks(node: Node, base_dir: &str, out: &mut Vec<Block>, inline_styled: &mut bool) {
    for c in elements(node) {
        let tag = local_lc(c);
        // style= on a block — inline cascade is not implemented: input to the verdict.
        if attr(c, "style").is_some() {
            *inline_styled = true;
        }
        match tag.as_str() {
            "p" | "li" | "dd" | "dt" | "pre" => {
                let line = xhtml_inlines(c, base_dir, inline_styled);
                out.push(styled(c, &tag, Block::Paragraph(line)));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let line = xhtml_inlines(c, base_dir, inline_styled);
                out.push(styled(c, &tag, Block::Subtitle(line)));
            }
            "blockquote" => {
                let mut inner = Vec::new();
                xhtml_blocks(c, base_dir, &mut inner, inline_styled);
                out.push(styled(c, &tag, Block::Cite(inner)));
            }
            "hr" => out.push(Block::EmptyLine),
            "img" | "image" => {
                if let Some(src) = attr(c, "src").or_else(|| attr(c, "href")) {
                    out.push(Block::Image {
                        href: container::resolve(base_dir, src),
                    });
                }
            }
            // Wrappers (div etc.) are unwrapped WITHOUT preserving coordinates:
            // they are absent from our HTML, and the webview does not match
            // their rules either (the "coordinate system" invariant, P-007).
            _ => xhtml_blocks(c, base_dir, out, inline_styled),
        }
    }
}

/// Wrap a leaf block in the source node's style coordinates: the source tag is
/// rendered by `html.rs` as is — the webview and Rust matching coincide.
fn styled(node: Node, tag: &str, inner: Block) -> Block {
    Block::Styled {
        key: crate::dom::StyleKey {
            tag: tag.to_string(),
            classes: attr(node, "class").unwrap_or_default().to_string(),
            id: attr(node, "id").unwrap_or_default().to_string(),
        },
        inner: Box::new(inner),
    }
}

fn xhtml_inlines(node: Node, base_dir: &str, inline_styled: &mut bool) -> Vec<Inline> {
    let mut out = Vec::new();
    for c in node.children() {
        if c.is_text() {
            if let Some(t) = c.text() {
                out.push(Inline::Text(t.to_string()));
            }
        } else if c.is_element() {
            if attr(c, "class").is_some() || attr(c, "style").is_some() {
                *inline_styled = true; // inline cascade is not implemented — verdict
            }
            match local_lc(c).as_str() {
                "em" | "i" | "cite" | "dfn" | "var" => {
                    out.push(Inline::Emphasis(xhtml_inlines(c, base_dir, inline_styled)));
                }
                "strong" | "b" => {
                    out.push(Inline::Strong(xhtml_inlines(c, base_dir, inline_styled)));
                }
                "code" | "kbd" | "samp" | "tt" => {
                    out.push(Inline::Code(xhtml_inlines(c, base_dir, inline_styled)));
                }
                "u" => out.push(Inline::Underline(xhtml_inlines(c, base_dir, inline_styled))),
                "s" | "strike" | "del" => {
                    out.push(Inline::Strikethrough(xhtml_inlines(
                        c,
                        base_dir,
                        inline_styled,
                    )));
                }
                "sub" => out.push(Inline::Subscript(xhtml_inlines(c, base_dir, inline_styled))),
                "sup" => out.push(Inline::Superscript(xhtml_inlines(
                    c,
                    base_dir,
                    inline_styled,
                ))),
                "br" => out.push(Inline::LineBreak),
                "a" => {
                    let href = attr(c, "href").unwrap_or_default().to_string();
                    let kind = if href.starts_with('#') {
                        LinkKind::Internal
                    } else {
                        LinkKind::External
                    };
                    out.push(Inline::Link {
                        href,
                        kind,
                        content: xhtml_inlines(c, base_dir, inline_styled),
                    });
                }
                "img" | "image" => {
                    if let Some(src) = attr(c, "src").or_else(|| attr(c, "href")) {
                        out.push(Inline::Image {
                            href: container::resolve(base_dir, src),
                        });
                    }
                }
                // span and the rest — take the content as is.
                _ => out.extend(xhtml_inlines(c, base_dir, inline_styled)),
            }
        }
    }
    out
}

// ─────────────────────────────── helpers ───────────────────────────────

fn local<'a>(node: Node<'a, 'a>) -> &'a str {
    node.tag_name().name()
}

fn local_lc(node: Node) -> String {
    node.tag_name().name().to_ascii_lowercase()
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

// ───────────────────── XHTML → HTML serialization (raw path) ─────────────────────
