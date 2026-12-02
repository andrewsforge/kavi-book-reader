//! Engine CSS cascade: base sheet + the book's author sheets → block declarations.
//!
//! Mirrors the webview model (P-007): selectors are matched FAITHFULLY via
//! `simplecss::Element` over the ancestor chain of our HTML output; application
//! order is specificity, then sheet/rule order (later wins), with `!important`
//! declarations applied after the normal ones.
//!
//! `simplecss` silently swallows @-rules and unsupported selectors (fact
//! T-000), so the inventory of non-portable constructs is a separate pre-pass
//! over the raw text ([`detect_unsupported`]).

use simplecss::{AttributeOperator, Declaration, Element, PseudoClass, StyleSheet};

/// Style coordinates of a node in the tree of our HTML output.
#[derive(Clone, Copy, Debug, Default)]
pub struct NodeKey<'s> {
    /// Tag in lowercase (as emitted by `html.rs`).
    pub tag: &'s str,
    /// `class` attribute as in the source (space-separated classes; empty — none).
    pub classes: &'s str,
    /// `id` attribute (empty — none).
    pub id: &'s str,
}

/// Element for matching: a slice of the ancestor chain (root → leaf) + position.
#[derive(Clone, Copy)]
struct ChainEl<'c, 's> {
    chain: &'c [NodeKey<'s>],
    idx: usize,
}

impl Element for ChainEl<'_, '_> {
    fn parent_element(&self) -> Option<Self> {
        self.idx.checked_sub(1).map(|idx| ChainEl {
            chain: self.chain,
            idx,
        })
    }

    /// Siblings are not represented in the ancestor chain: the `+` combinator
    /// never matches (rules using it are detected by the pre-pass and send the
    /// book to fallback).
    fn prev_sibling_element(&self) -> Option<Self> {
        None
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.chain[self.idx].tag.eq_ignore_ascii_case(name)
    }

    fn attribute_matches(&self, local_name: &str, operator: AttributeOperator<'_>) -> bool {
        let key = self.chain[self.idx];
        match local_name {
            // .class → [class~=v]
            "class" => match operator {
                AttributeOperator::Contains(v) => key.classes.split_whitespace().any(|c| c == v),
                AttributeOperator::Exists => !key.classes.is_empty(),
                AttributeOperator::Matches(v) => key.classes == v,
                AttributeOperator::StartsWith(_) => false,
            },
            // #id → [id=v]
            "id" => match operator {
                AttributeOperator::Matches(v) => !key.id.is_empty() && key.id == v,
                AttributeOperator::Exists => !key.id.is_empty(),
                AttributeOperator::Contains(_) | AttributeOperator::StartsWith(_) => false,
            },
            // html.rs emits no other attributes — they never match (as in the webview)
            _ => false,
        }
    }

    /// Pseudo-classes are outside the model: never match (rules using them go
    /// through the pre-pass).
    fn pseudo_class_matches(&self, _class: PseudoClass<'_>) -> bool {
        false
    }
}

/// Parsed cascade: sheets in order (base first, author sheets by inclusion).
pub struct Cascade<'a> {
    sheets: Vec<StyleSheet<'a>>,
    /// Global application order: (specificity, sheet, rule), ascending.
    order: Vec<([u8; 3], usize, usize)>,
}

impl<'a> Cascade<'a> {
    /// Parse the sheets. `sheets[0]` is the base sheet, the rest are author sheets in order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn parse(sheets: &[&'a str]) -> Self {
        let sheets: Vec<StyleSheet<'a>> = sheets.iter().map(|s| StyleSheet::parse(s)).collect();
        let mut order = Vec::new();
        for (si, sheet) in sheets.iter().enumerate() {
            for (ri, rule) in sheet.rules.iter().enumerate() {
                order.push((rule.selector.specificity(), si, ri));
            }
        }
        // Specificity dominates; on a tie — sheet order, then rule order
        // (later wins: the consumer applies in order, overwriting earlier ones).
        // Tuples are unique by (sheet, rule), so instability is irrelevant.
        order.sort_unstable();
        Self { sheets, order }
    }

    /// Declarations applicable to the node with ancestor chain `chain` (root →
    /// leaf, the last element is matched). Order is application order: a later
    /// declaration overrides an earlier one; `!important` ones come after the normal ones.
    #[must_use]
    pub fn declarations(&self, chain: &[NodeKey<'_>]) -> Vec<&Declaration<'a>> {
        if chain.is_empty() {
            return Vec::new();
        }
        let el = ChainEl {
            chain,
            idx: chain.len() - 1,
        };
        let mut normal = Vec::new();
        let mut important = Vec::new();
        for &(_, si, ri) in &self.order {
            let rule = &self.sheets[si].rules[ri];
            if rule.selector.matches(&el) {
                for d in &rule.declarations {
                    if d.important {
                        important.push(d);
                    } else {
                        normal.push(d);
                    }
                }
            }
        }
        normal.extend(important);
        normal
    }
}

/// Constructs the webview will apply but our cascade will not.
///
/// Grounds for routing the book to the JS fallback (verdict T-006). Scanned
/// over the raw text: `simplecss` swallows them silently (fact T-000), so
/// detection through it is impossible.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn detect_unsupported(css: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let body = strip_comments(css);
    if body.contains("@media") {
        found.push("@media");
    }
    if body.contains("@import") {
        found.push("@import");
    }
    // Selector part: up to the '{' of each rule.
    for rule_head in selector_heads(&body) {
        if rule_head.contains('[') && !found.contains(&"attribute-selector") {
            found.push("attribute-selector");
        }
        if rule_head.contains('~') && !found.contains(&"sibling-combinator") {
            found.push("sibling-combinator");
        }
        if rule_head.contains('+') && !found.contains(&"adjacent-combinator") {
            found.push("adjacent-combinator");
        }
        if rule_head.contains(':') && !found.contains(&"pseudo") {
            found.push("pseudo");
        }
    }
    found
}

/// Re-scope a sheet to a fragment (per-fragment scoping).
///
/// Every top-level selector is prefixed with `.{frag} ` — the chapter's sheet
/// affects only its own blocks (the crengine `DocFragment` stack expressed via
/// CSS, invariant P-007). @-rules (including @font-face) are not prefixed —
/// they are global, like crengine's fontList. A `body`/`html` selector is
/// replaced by `.{frag}` itself: the chapter's body styles are inherited by
/// its content, as in a browser.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn scope_css(css: &str, frag: &str) -> String {
    let mut out = String::with_capacity(css.len() + 256);
    let mut depth = 0_i32;
    let mut seg_start = 0_usize;
    let mut at_block = false;
    let bytes = css.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'{' => {
                if depth == 0 {
                    let head = &css[seg_start..i];
                    if head.trim_start().starts_with('@') {
                        at_block = true;
                        out.push_str(head);
                    } else {
                        // prefix every selector in the list (top-level split:
                        // commas inside brackets are red constructs, such books
                        // go to the fallback anyway)
                        let scoped: Vec<String> = head
                            .split(',')
                            .map(|sel| scope_selector(sel.trim(), frag))
                            .collect();
                        out.push_str(&scoped.join(", "));
                    }
                    out.push('{');
                } else {
                    // nested block (@media etc.) — as is
                    out.push_str(&css[seg_start..=i]);
                }
                seg_start = i + 1;
                depth += 1;
            }
            b'}' => {
                out.push_str(&css[seg_start..=i]);
                seg_start = i + 1;
                depth -= 1;
                if depth <= 0 {
                    depth = 0;
                    at_block = false;
                }
            }
            b';' if depth == 0 => {
                // single-line @-rules (@import …;) — as is
                out.push_str(&css[seg_start..=i]);
                seg_start = i + 1;
            }
            _ => {}
        }
    }
    out.push_str(&css[seg_start..]);
    let _ = at_block;
    out
}

fn scope_selector(sel: &str, frag: &str) -> String {
    if sel.is_empty() {
        return String::new();
    }
    // body/html head: chapter-root styles = fragment-container styles
    let mut parts = sel.splitn(2, char::is_whitespace);
    let head = parts.next().unwrap_or_default();
    let tail = parts.next().unwrap_or_default().trim();
    if head.eq_ignore_ascii_case("body") || head.eq_ignore_ascii_case("html") {
        if tail.is_empty() {
            return format!(".{frag}");
        }
        return format!(".{frag} {tail}");
    }
    format!(".{frag} {sel}")
}

/// Sheet sanitizer: keep only what the engine can reproduce.
///
/// Mirrors the crengine principle: lvstsheet applies what it understands and
/// ignores the rest — it has a single layer. We have two (webview + Rust), so
/// the "support level" is materialized by a filter: the webview receives
/// EXACTLY what the engine computes — parity by construction for any book, no
/// JS fallback needed. Cut out: @-rules (except @font-face — it is global and
/// needed by the canvas measurer), rules with non-portable selectors (pseudo,
/// attribute, `~`/`+`), non-reproducible declarations (float/width/letter-spacing/…,
/// see [`decl_supported`]), dangerous declarations on bare inline tags (font-size
/// increase/bold — the calculation would underestimate widths). Removed entries
/// go to `removed` (trace diagnostics of how degraded the rendering is).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn sanitize_css(css: &str, removed: &mut Vec<String>) -> String {
    const INLINE_TAGS: &[&str] = &[
        "a", "em", "i", "strong", "b", "u", "s", "span", "sub", "sup", "small", "big", "code",
        "tt", "dfn", "var", "kbd", "samp", "cite",
    ];
    let body = strip_comments(css);
    let mut out = String::with_capacity(body.len());
    let bytes = body.as_bytes();
    let mut i = 0_usize;
    let mut seg = 0_usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                let head_raw = body[seg..i].trim();
                let head = head_raw.to_ascii_lowercase();
                let end = block_end(&body, i);
                if head.starts_with('@') {
                    if head.starts_with("@font-face") {
                        out.push_str(&body[seg..end]); // needed by the canvas measurer
                    } else {
                        removed.push(head_raw.to_string());
                    }
                } else if head.contains(':')
                    || head.contains('[')
                    || head.contains('~')
                    || head.contains('+')
                {
                    removed.push(head_raw.to_string());
                } else {
                    let bare_inline = head.split(',').any(|sel| {
                        let last = sel.trim().rsplit([' ', '>']).next().unwrap_or("");
                        !last.contains('.') && !last.contains('#') && INLINE_TAGS.contains(&last)
                    });
                    let decls = &body[i + 1..end.saturating_sub(1)];
                    let kept: Vec<&str> = decls
                        .split(';')
                        .filter(|d| {
                            let mut kv = d.splitn(2, ':');
                            let name = kv.next().unwrap_or("").trim().to_ascii_lowercase();
                            let value = kv.next().unwrap_or("").trim();
                            if name.is_empty() {
                                return false;
                            }
                            let ok = decl_supported(&name, value, bare_inline);
                            if !ok {
                                removed.push(format!("{head_raw} {{ {name}: {value} }}"));
                            }
                            ok
                        })
                        .collect();
                    if !kept.is_empty() {
                        out.push_str(head_raw);
                        out.push('{');
                        out.push_str(&kept.join(";"));
                        out.push('}');
                    }
                }
                i = end;
                seg = end;
                continue;
            }
            b';' => {
                let stmt = body[seg..i].trim();
                if stmt.starts_with('@') {
                    removed.push(stmt.to_string()); // @import etc.
                } else {
                    out.push_str(&body[seg..=i]);
                }
                seg = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// End of a `{...}` block (nesting-aware), the index PAST the closing brace.
fn block_end(css: &str, open: usize) -> usize {
    let mut depth = 0_i32;
    for (j, b) in css.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    css.len()
}

/// Declaration is reproducible by the engine (and safe on bare inline tags).
fn decl_supported(name: &str, value: &str, bare_inline: bool) -> bool {
    const SUPPORTED: &[&str] = &[
        "font-size",
        "line-height",
        "font-weight",
        "font-style",
        "font-family",
        "text-align",
        "text-indent",
        "margin",
        "margin-top",
        "margin-bottom",
        "margin-left",
        "margin-right",
        "padding",
        "padding-top",
        "padding-bottom",
        "padding-left",
        "padding-right",
        "display",
        "height",
        "page-break-before",
        "break-before",
        "page-break-after",
        "break-after",
        "page-break-inside",
        "break-inside",
    ];
    const GREEN: &[&str] = &[
        "color",
        "text-decoration",
        "text-transform",
        "text-shadow",
        "vertical-align",
        "list-style",
        "list-style-type",
        "list-style-position",
        "hyphens",
        "orphans",
        "widows",
        "visibility",
        "cursor",
        "quotes",
        "font-variant",
        "src",
    ];
    // vendor-prefixed — harmless (the webview ignores them)
    if name.starts_with('-') || name.starts_with("oeb-") || name.starts_with("mso-") {
        return true;
    }
    if bare_inline {
        // no inline cascade: keep only non-layout properties and a safe
        // font-size decrease (the calculation being wider than reality can only add slack)
        let v = value.to_ascii_lowercase();
        return match name {
            "font-size" => {
                v.strip_suffix("em")
                    .and_then(|x| x.trim().parse::<f32>().ok())
                    .is_some_and(|x| x <= 1.0)
                    || v.strip_suffix('%')
                        .and_then(|x| x.trim().parse::<f32>().ok())
                        .is_some_and(|x| x <= 100.0)
            }
            "font-weight" => v == "normal" || v == "400",
            "line-height" => true, // inline line-height does not grow the block's line
            _ => {
                GREEN.contains(&name)
                    || name.starts_with("background")
                    || name.starts_with("border")
            }
        };
    }
    if SUPPORTED.contains(&name) || GREEN.contains(&name) {
        return true;
    }
    if name == "white-space" {
        return value.trim().eq_ignore_ascii_case("normal");
    }
    name.starts_with("background")
        || name.starts_with("border")
        || name.starts_with("outline")
        || name.starts_with("overflow")
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start..].find("*/") {
            Some(end) => rest = &rest[start + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Selector heads of top-level rules (text up to `{`), excluding bodies and
/// @-blocks (their content is not selectors).
fn selector_heads(css: &str) -> Vec<&str> {
    let mut heads = Vec::new();
    let mut depth = 0_i32;
    let mut head_start = 0_usize;
    let mut at_block = false;
    for (i, b) in css.bytes().enumerate() {
        match b {
            b'{' => {
                if depth == 0 {
                    let head = css[head_start..i].trim();
                    if head.starts_with('@') {
                        at_block = true;
                    } else if !at_block {
                        heads.push(head);
                    }
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth <= 0 {
                    depth = 0;
                    at_block = false;
                    head_start = i + 1;
                }
            }
            b';' if depth == 0 => {
                head_start = i + 1; // @import …; and other single-line statements
            }
            _ => {}
        }
    }
    heads
}

/// Shared semantic defaults used by both native layout and browser presentation.
pub use super::reader::BASE_CSS;
