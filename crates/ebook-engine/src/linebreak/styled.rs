//! Synchronous author-style compatibility walker.
//!
//! Standard and authored geometry share `ComputedStyle` and the reader recipes.
//! Encounter-local consumers resolve full ancestor chains through `style::reader::Resolver`.

mod encounter;

use std::collections::HashMap;

use crate::dom::{Block, Document, Inline, StyleKey};
use crate::style::cascade::{scope_css, Cascade, NodeKey, BASE_CSS};
use crate::style::computed::{compute, ComputedStyle, StyleDiag};

use super::{break_para, leaf_line, Ctx, AVOID_INSIDE, BREAK_AFTER, BREAK_BEFORE};

/// The pass's style engine: cascade + a memo of computed styles.
pub(super) struct StyleEngine<'a> {
    cascade: Cascade<'a>,
    col_width: f32,
    root: ComputedStyle,
    /// Memo by (fragment, StyleKey): within a fragment there is a single parent —
    /// its id is exactly the fragment number (the T-004 requirement).
    memo: HashMap<(u32, StyleKey), ComputedStyle>,
    /// Styles of fragment sections (the parents of blocks).
    frag_styles: HashMap<u32, ComputedStyle>,
    /// Diagnostics: red flags (a verdict input) + the family-string interner.
    pub diag: StyleDiag,
}

/// Prepared sheet texts: they own the strings for `Cascade<'a>`.
pub struct SheetSet {
    texts: Vec<String>,
}

impl SheetSet {
    /// Assemble the computation sheets: BASE + theme + author sheets (scoped as in the webview).
    #[must_use]
    pub fn build(doc: &Document, theme_css: &str) -> Self {
        let mut texts = vec![BASE_CSS.to_string(), theme_css.to_string()];
        for (frag, css) in &doc.stylesheets {
            texts.push(scope_css(css, &format!("frag-{frag}")));
        }
        Self { texts }
    }
}

impl<'a> StyleEngine<'a> {
    pub(super) fn new(
        sheets: &'a SheetSet,
        base_font: f32,
        line_height: f32,
        col_width: f32,
        root_font_size: f32,
    ) -> Self {
        let refs: Vec<&str> = sheets.texts.iter().map(String::as_str).collect();
        let cascade = Cascade::parse(&refs);
        let mut diag = StyleDiag::new();
        let root = ComputedStyle {
            root_font_size,
            ..ComputedStyle::root(base_font, line_height)
        };
        let root = compute(
            &cascade.declarations(&[NodeKey {
                tag: "body",
                classes: "",
                id: "",
            }]),
            &root,
            col_width,
            false,
            &mut diag,
        );
        Self {
            cascade,
            col_width,
            root,
            memo: HashMap::new(),
            frag_styles: HashMap::new(),
            diag,
        }
    }

    /// Style of a fragment section (the parent of all its blocks).
    fn frag_style(&mut self, frag: u32) -> ComputedStyle {
        if let Some(st) = self.frag_styles.get(&frag) {
            return *st;
        }
        let class = format!("frag-{frag}");
        let chain = [NodeKey {
            tag: "section",
            classes: &class,
            id: "",
        }];
        let decls = self.cascade.declarations(&chain);
        let st = compute(&decls, &self.root, self.col_width, true, &mut self.diag);
        self.frag_styles.insert(frag, st);
        st
    }

    /// Computed style of a Styled block (memo by `(frag, StyleKey)`).
    pub(super) fn block_style(
        &mut self,
        frag: u32,
        key: &StyleKey,
        textual: bool,
    ) -> ComputedStyle {
        let memo_key = (frag, key.clone());
        if let Some(st) = self.memo.get(&memo_key) {
            return *st;
        }
        let parent = self.frag_style(frag);
        let class = format!("frag-{frag}");
        let chain = [
            NodeKey {
                tag: "section",
                classes: &class,
                id: "",
            },
            NodeKey {
                tag: &key.tag,
                classes: &key.classes,
                id: &key.id,
            },
        ];
        let decls = self.cascade.declarations(&chain);
        let st = compute(&decls, &parent, self.col_width, textual, &mut self.diag);
        self.memo.insert(memo_key, st);
        st
    }
}

/// A block is "textual" for the height criterion: it contains non-whitespace text.
/// Converter-emitted `p.empty-line {{ height: 1em }}` are empty paragraphs, and height
/// on them is legitimate (a fact of the corpus: that is how empty lines are marked up).
pub(super) fn has_text(b: &Block) -> bool {
    fn inl(list: &[Inline]) -> bool {
        list.iter().any(|i| match i {
            Inline::Text(t) => !t.trim().is_empty(),
            Inline::Emphasis(c)
            | Inline::Strong(c)
            | Inline::Code(c)
            | Inline::Underline(c)
            | Inline::Strikethrough(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => inl(c),
            Inline::Link { content, .. } | Inline::Styled { content, .. } => inl(content),
            Inline::LineBreak | Inline::Image { .. } => false,
        })
    }
    match b {
        Block::Paragraph(line) | Block::Subtitle(line) => inl(line),
        Block::Cite(children) => children.iter().any(has_text),
        Block::Styled { inner, .. } => has_text(inner),
        _ => false,
    }
}

/// Lay out a Styled block by its computed style (display:none is excluded
/// before layout by `strip_display_none`; the check here is a safeguard).
pub(super) fn walk_styled<'a>(
    key: &'a StyleKey,
    inner: &'a Block,
    frag: u32,
    cx: &mut Ctx<'a>,
    eng: &mut StyleEngine<'_>,
) {
    if eng.block_style(frag, key, has_text(inner)).display_none {
        return;
    }
    super::flush_anchors(cx);
    emit_styled(key, inner, frag, eng.col_width, &mut 0, cx, eng);
    cx.block += 1;
}

fn emit_styled(
    key: &StyleKey,
    inner: &Block,
    frag: u32,
    width: f32,
    atom: &mut u32,
    cx: &mut Ctx<'_>,
    eng: &mut StyleEngine<'_>,
) {
    let st = eng.block_style(frag, key, has_text(inner));
    let flags = u8::from(st.break_before) * BREAK_BEFORE
        + u8::from(st.break_after) * BREAK_AFTER
        + u8::from(st.break_inside_avoid) * AVOID_INSIDE;
    let start = cx.flow.lines.len();
    let width = (width - st.horizontal_inset()).max(40.0);
    let box_frame = st.padding_top + st.padding_bottom + st.borders[0] + st.borders[2];
    match inner {
        Block::Paragraph(line) | Block::Subtitle(line) => {
            // One face can be requested with different author line spacing.
            let line_height =
                cx.m.extra
                    .iter()
                    .find(|face| {
                        face.family == st.font_family
                            && face.size.to_bits() == st.font_size.to_bits()
                            && face.weight == st.weight
                            && face.italic == st.italic
                            && face.line_height > 0.0
                            && (face.css_line_height == 0.0
                                || ({
                                    let measured = face.css_line_height * st.font_size;
                                    measured - st.line_height
                                })
                                .abs()
                                    <= f32::EPSILON * st.line_height.abs().max(1.0) * 4.0)
                    })
                    .map_or_else(
                        || {
                            if st.font_family == 0
                                && st.font_size.to_bits() == cx.p.font_size.to_bits()
                                && st.line_height.to_bits() == eng.root.line_height.to_bits()
                            {
                                cx.p.line_height
                            } else {
                                st.line_height.floor()
                            }
                        },
                        |face| face.line_height,
                    );
            let count = break_para(
                line,
                width,
                st.font_size,
                line_height,
                st.weight,
                st.italic,
                st.font_family,
                st.text_indent,
                st.before(),
                st.after(),
                cx.block,
                *atom,
                cx,
            );
            *atom += count;
        }
        Block::Cite(children) => {
            for child in children {
                if let Block::Styled { key, inner } = child {
                    emit_styled(key, inner, frag, width, atom, cx, eng);
                } else {
                    super::containers::emit(child, width, st.italic, 2, atom, cx);
                }
            }
            if let Some(first) = cx.flow.lines.get_mut(start) {
                first.height += st.before();
            }
            if cx.flow.lines.len() > start {
                if let Some(last) = cx.flow.lines.last_mut() {
                    last.height += st.after();
                }
            }
        }
        Block::Image { .. } | Block::Cover { .. } => {
            let height = super::images::block_height(cx, *atom);
            leaf_line(height, *atom, cx);
            cx.flow.objects.insert(cx.flow.lines.len() - 1);
            *atom += 1;
        }
        _ => {
            let height = st.height.unwrap_or(cx.styles.gap).max(box_frame);
            leaf_line(height + st.margin_top + st.margin_bottom, *atom, cx);
            *atom += 1;
        }
    }
    if cx.flow.lines.len() == start {
        // Reader boxes use border-box sizing, including empty authored blocks.
        let height = st.height.unwrap_or(0.0).max(box_frame) + st.margin_top + st.margin_bottom;
        leaf_line(height, *atom, cx);
        *atom += 1;
    }
    apply_flags(cx, start, flags);
}

fn apply_flags(cx: &mut Ctx<'_>, start: usize, flags: u8) {
    if flags == 0 {
        return;
    }
    if flags & BREAK_BEFORE != 0 {
        if let Some(first) = cx.flow.lines.get_mut(start) {
            first.flags |= BREAK_BEFORE;
        }
    }
    if flags & BREAK_AFTER != 0 && cx.flow.lines.len() > start {
        if let Some(last) = cx.flow.lines.last_mut() {
            last.flags |= BREAK_AFTER;
        }
    }
    if flags & AVOID_INSIDE != 0 {
        for l in &mut cx.flow.lines[start..] {
            l.flags |= AVOID_INSIDE;
        }
    }
}

/// A requested layout face, resolved by the browser including book `@font-face` rules.
#[derive(Clone, Debug)]
pub struct FaceReq {
    pub family: String,
    pub family_idx: u16,
    /// Requested font size, px.
    pub size: f32,
    /// Resolved CSS font weight.
    pub weight: u16,
    pub italic: bool,
    /// Unitless CSS line-height multiplier for the measurement.
    pub line_height: f32,
    /// Exact standard-role glyph demand; `None` retains the full compatibility table.
    /// Sparse tables must not serve approximate or out-of-scope face lookups.
    pub glyphs: Option<String>,
    /// Whether this measurement batch needs a line box rather than cached spacing.
    pub line_box: bool,
}

/// The set of the book's author-defined font combinations to measure.
///
/// Collected from styled blocks and their semantic inline spans: the top `cap`
/// by encounter count; the rest retain the compatibility `face_for` scaling.
/// `root_font_size` must match the measured document root for rem-based faces.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn collect_faces(
    doc: &Document,
    theme_css: &str,
    base_font: f32,
    line_height: f32,
    col_width: f32,
    cap: usize,
    root_font_size: f32,
) -> Vec<FaceReq> {
    let sheets = SheetSet::build(doc, theme_css);
    let mut eng = StyleEngine::new(&sheets, base_font, line_height, col_width, root_font_size);
    let (sup_scale, code_scale) = inline_scales(base_font, line_height, col_width);
    let mut counts: HashMap<FaceKey, usize> = HashMap::new();
    for (i, b) in doc.body.iter().enumerate() {
        let frag = u32::try_from(i).unwrap_or(u32::MAX);
        if let Block::Section(sec) = b {
            let mut pending: Vec<_> = sec.children.iter().rev().collect();
            while let Some(ch) = pending.pop() {
                if let Block::Styled { key, inner } = ch {
                    let textual = matches!(
                        &**inner,
                        Block::Paragraph(_) | Block::Subtitle(_) | Block::Cite(_)
                    );
                    let st = eng.block_style(frag, key, textual);
                    // Preserve the styled walker's order and family identities.
                    if let Block::Cite(children) = &**inner {
                        pending.extend(
                            children
                                .iter()
                                .rev()
                                .filter(|child| matches!(child, Block::Styled { .. })),
                        );
                    }
                    if let Block::Paragraph(inlines) | Block::Subtitle(inlines) = &**inner {
                        inline_faces(inlines, st, base_font, sup_scale, code_scale, &mut counts);
                    }
                    let size_bits = st.font_size.to_bits();
                    let base_bits = base_font.to_bits();
                    // the base combination is already measured by the three faces
                    if st.font_family == 0
                        && size_bits == base_bits
                        && st.weight == 400
                        && !st.italic
                        && st.line_height.to_bits() == eng.root.line_height.to_bits()
                    {
                        continue;
                    }
                    *counts
                        .entry((
                            st.font_family,
                            size_bits,
                            st.weight,
                            st.italic,
                            st.line_height.to_bits(),
                        ))
                        .or_insert(0) += 1;
                }
            }
        }
    }
    let mut sorted: Vec<_> = counts.into_iter().collect();
    sorted.sort_by_key(|&((family, size, weight, italic, line), count)| {
        (std::cmp::Reverse(count), family, size, weight, italic, line)
    });
    let total = sorted.len();
    let reqs: Vec<FaceReq> = sorted
        .into_iter()
        .take(cap)
        .map(|((fam, size_bits, weight, italic, line), _)| FaceReq {
            family: if fam == super::roles::MONOSPACE_FAMILY {
                crate::style::reader::CODE_FAMILY.to_owned()
            } else {
                eng.diag
                    .families
                    .get(usize::from(fam))
                    .cloned()
                    .unwrap_or_default()
            },
            family_idx: fam,
            size: f32::from_bits(size_bits),
            weight,
            italic,
            line_height: f32::from_bits(line) / f32::from_bits(size_bits),
            glyphs: None,
            line_box: true,
        })
        .collect();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(total, measured = reqs.len(), cap, "collect_faces");
    let _ = total;
    reqs
}

fn inline_scales(base_font: f32, line_height: f32, col_width: f32) -> (f32, f32) {
    let mut defaults = crate::style::reader::Resolver::new(
        &[BASE_CSS],
        ComputedStyle::root(base_font, line_height),
        "",
    );
    let sup_scale = defaults
        .resolve(
            &[NodeKey {
                tag: "sup",
                classes: "",
                id: "",
            }],
            col_width,
            false,
        )
        .font_size
        / base_font;
    let code_scale = defaults
        .resolve(
            &[NodeKey {
                tag: "code",
                classes: "",
                id: "",
            }],
            col_width,
            false,
        )
        .font_size
        / base_font;
    (sup_scale, code_scale)
}

type FaceKey = (u16, u32, u16, bool, u32);

fn inline_faces(
    inlines: &[Inline],
    parent: ComputedStyle,
    base_size: f32,
    sup_scale: f32,
    code_scale: f32,
    counts: &mut HashMap<FaceKey, usize>,
) {
    for inline in inlines {
        let mut style = parent;
        let children = match inline {
            Inline::Strong(children) => {
                style.weight = super::atoms::strong_weight(style.weight);
                children
            }
            Inline::Emphasis(children) => {
                style.italic = true;
                children
            }
            Inline::Code(children) => {
                style.font_family = super::roles::MONOSPACE_FAMILY;
                style.font_size *= code_scale;
                children
            }
            Inline::Subscript(children) | Inline::Superscript(children) => {
                style.font_size *= sup_scale;
                children
            }
            Inline::Link {
                kind: crate::dom::LinkKind::Note,
                content,
                ..
            } => {
                style.font_size *= sup_scale;
                content
            }
            Inline::Underline(children)
            | Inline::Strikethrough(children)
            | Inline::Link {
                content: children, ..
            }
            | Inline::Styled {
                content: children, ..
            } => children,
            _ => continue,
        };
        if let Some(factor) = style.line_height_factor {
            style.line_height = style.font_size * factor;
        }
        let default_face = style.font_family == 0
            && style.font_size.to_bits() == base_size.to_bits()
            && matches!(
                (style.weight, style.italic),
                (400 | 700, false) | (400, true)
            );
        if !children.is_empty() && !default_face {
            *counts
                .entry((
                    style.font_family,
                    style.font_size.to_bits(),
                    style.weight,
                    style.italic,
                    style.line_height.to_bits(),
                ))
                .or_default() += 1;
        }
        inline_faces(children, style, base_size, sup_scale, code_scale, counts);
    }
}

/// Remove blocks with `display: none` (computed by the cascade) from the model.
///
/// Done BEFORE rendering and layout: the numbering shifts in lockstep on both
/// sides (the P-007 invariant; the node is absent from both the HTML and the layout).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn strip_display_none(doc: &mut Document, base_font: f32, line_height: f32, col_width: f32) {
    if doc.stylesheets.is_empty() {
        return;
    }
    let sheets = SheetSet::build(doc, "");
    let mut eng = StyleEngine::new(
        &sheets,
        base_font,
        line_height,
        col_width,
        crate::style::reader::DEFAULT_ROOT_SIZE,
    );
    let mut body = std::mem::take(&mut doc.body);
    for (i, b) in body.iter_mut().enumerate() {
        let frag = u32::try_from(i).unwrap_or(u32::MAX);
        if let Block::Section(sec) = b {
            sec.children.retain(|ch| match ch {
                Block::Styled { key, inner } => {
                    let textual = has_text(inner);
                    !eng.block_style(frag, key, textual).display_none
                }
                _ => true,
            });
        }
    }
    doc.body = body;
}
