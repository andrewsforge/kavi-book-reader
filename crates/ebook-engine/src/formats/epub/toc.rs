//! Building the EPUB table of contents from `nav.xhtml`, `toc.ncx`, or a spine fallback.

use roxmltree::Node;

use crate::container::{self, Container};
use crate::dom::{Inline, Line, TocEntry};

use super::{attr, elements, local, text_of, Opf};

/// Spine-section data sufficient for a fallback table of contents.
pub(super) struct SpineTocSeed {
    path: String,
    title: Vec<Line>,
}

impl SpineTocSeed {
    crate::traceable_const! {
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn new(path: String, title: Vec<Line>) -> Self {
        Self { path, title }
    }
    }
}

/// Build the EPUB table of contents by priority `nav` → `ncx` → spine fallback.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn build_toc(
    container: &Container,
    opf_dir: &str,
    opf: &Opf,
    spine: &[SpineTocSeed],
) -> std::io::Result<Vec<TocEntry>> {
    container.check_cancelled()?;
    let nav_path = nav_path(opf_dir, opf);
    let ncx_path = ncx_path(opf_dir, opf);

    if let Some(path) = nav_path.as_deref() {
        if let Some(entries) = parse_nav(container, path)? {
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }

    if let Some(path) = ncx_path.as_deref() {
        if let Some(entries) = parse_ncx(container, path)? {
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }

    if nav_path.is_none() && ncx_path.is_none() {
        return Ok(fallback_toc(spine));
    }

    Ok(Vec::new())
}

/// Normalize an EPUB resource path relative to the OPF directory or another file.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn normalize_path(base_dir: &str, href: &str) -> String {
    let path = href
        .trim()
        .split_once('#')
        .map_or_else(|| href.trim(), |(path, _)| path.trim());
    container::resolve(base_dir, path)
}

fn nav_path(opf_dir: &str, opf: &Opf) -> Option<String> {
    opf.manifest
        .values()
        .find(|item| has_token(&item.properties, "nav"))
        .map(|item| normalize_path(opf_dir, &item.href))
}

fn ncx_path(opf_dir: &str, opf: &Opf) -> Option<String> {
    opf.spine_toc
        .as_deref()
        .and_then(|id| opf.manifest.get(id))
        .or_else(|| {
            opf.manifest.values().find(|item| {
                item.media_type
                    .eq_ignore_ascii_case("application/x-dtbncx+xml")
            })
        })
        .map(|item| normalize_path(opf_dir, &item.href))
}

fn parse_nav(container: &Container, nav_path: &str) -> std::io::Result<Option<Vec<TocEntry>>> {
    Ok(container.read_str(nav_path)?.and_then(|xml| {
        let doc = roxmltree::Document::parse(&xml).ok()?;
        let nav = doc.descendants().find(|node| {
            is_tag(*node, "nav") && attr(*node, "type").is_some_and(|value| has_token(value, "toc"))
        })?;
        let ol = nav.descendants().find(|node| is_tag(*node, "ol"))?;
        let mut entries = Vec::new();
        parse_nav_list(ol, nav_path, 1, &mut entries);
        Some(entries)
    }))
}

fn parse_nav_list(ol: Node, current_path: &str, level: u8, entries: &mut Vec<TocEntry>) {
    for li in elements(ol).filter(|node| is_tag(*node, "li")) {
        let mut nested_lists = Vec::new();

        for child in elements(li) {
            if is_tag(child, "ol") {
                nested_lists.push(child);
            }
        }

        let mut added_entry = false;
        if let Some(anchor) = nav_list_anchor(li) {
            if let (Some(title), Some(href)) = (text_of(anchor), attr(anchor, "href")) {
                if let Some(href) = normalize_href(current_path, href) {
                    entries.push(TocEntry { title, href, level });
                    added_entry = true;
                }
            }
        }

        let nested_level = if added_entry {
            level.saturating_add(1)
        } else {
            level
        };
        for nested in nested_lists {
            parse_nav_list(nested, current_path, nested_level, entries);
        }
    }
}

fn nav_list_anchor<'a>(node: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    elements(node).find_map(|child| {
        if is_tag(child, "ol") {
            None
        } else if is_tag(child, "a") {
            Some(child)
        } else {
            nav_list_anchor(child)
        }
    })
}

fn parse_ncx(container: &Container, ncx_path: &str) -> std::io::Result<Option<Vec<TocEntry>>> {
    Ok(container.read_str(ncx_path)?.and_then(|xml| {
        let doc = roxmltree::Document::parse(&xml).ok()?;
        let nav_map = doc.descendants().find(|node| is_tag(*node, "navMap"))?;
        let mut entries = Vec::new();
        parse_nav_points(nav_map, ncx_path, 1, &mut entries);
        Some(entries)
    }))
}

fn parse_nav_points(parent: Node, current_path: &str, level: u8, entries: &mut Vec<TocEntry>) {
    for point in elements(parent).filter(|node| is_tag(*node, "navPoint")) {
        if let (Some(title), Some(href)) = (nav_point_title(point), nav_point_href(point)) {
            if let Some(href) = normalize_href(current_path, href) {
                entries.push(TocEntry { title, href, level });
            }
        }

        parse_nav_points(point, current_path, level.saturating_add(1), entries);
    }
}

fn nav_point_title(point: Node) -> Option<String> {
    let label = elements(point).find(|node| is_tag(*node, "navLabel"))?;
    let text = elements(label).find(|node| is_tag(*node, "text"))?;
    text_of(text)
}

fn nav_point_href<'a>(point: Node<'a, 'a>) -> Option<&'a str> {
    let content = elements(point).find(|node| is_tag(*node, "content"))?;
    attr(content, "src")
}

fn normalize_href(current_path: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }

    let (path_part, fragment) = href
        .split_once('#')
        .map_or((href, None), |(path, fragment)| {
            (path, (!fragment.is_empty()).then_some(fragment))
        });
    if path_part.trim().is_empty() {
        return Some(fragment.map_or_else(
            || current_path.to_string(),
            |fragment| format!("#{fragment}"),
        ));
    }

    let path = normalize_path(&container::dir_of(current_path), path_part);

    Some(match fragment {
        Some(fragment) => format!("{path}#{fragment}"),
        None => path,
    })
}

fn fallback_toc(spine: &[SpineTocSeed]) -> Vec<TocEntry> {
    let mut entries = Vec::with_capacity(spine.len());
    for seed in spine {
        let title = title_from_lines(&seed.title).unwrap_or_else(|| file_name(&seed.path));
        entries.push(TocEntry {
            title,
            href: seed.path.clone(),
            level: 1,
        });
    }
    entries
}

fn title_from_lines(lines: &[Line]) -> Option<String> {
    let mut words = Vec::new();
    for line in lines {
        collect_inline_text(line, &mut words);
    }
    let title = words.join(" ");
    (!title.is_empty()).then_some(title)
}

fn collect_inline_text(items: &[Inline], words: &mut Vec<String>) {
    for item in items {
        match item {
            Inline::Text(text) => words.extend(text.split_whitespace().map(str::to_string)),
            Inline::Emphasis(content)
            | Inline::Strong(content)
            | Inline::Strikethrough(content)
            | Inline::Underline(content)
            | Inline::Subscript(content)
            | Inline::Superscript(content)
            | Inline::Code(content)
            | Inline::Styled { content, .. }
            | Inline::Link { content, .. } => collect_inline_text(content, words),
            Inline::Image { .. } | Inline::LineBreak => {}
        }
    }
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

fn has_token(value: &str, token: &str) -> bool {
    value
        .split_whitespace()
        .any(|candidate| candidate.eq_ignore_ascii_case(token))
}

fn is_tag(node: Node, tag: &str) -> bool {
    node.is_element() && local(node).eq_ignore_ascii_case(tag)
}
