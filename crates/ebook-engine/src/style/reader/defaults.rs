//! Pre-resolved standard roles for the synchronous compatibility line walker.

use super::{NodeKey, ReaderStyle, Resolver, BASE_CSS, FOOT_CSS};
use crate::linebreak::{LayoutParams, HEADING_FAMILY, NOTE_FAMILY, VERSE_FAMILY};
use crate::style::computed::ComputedStyle;

#[derive(Clone, Copy)]
pub struct Defaults {
    pub body: ComputedStyle,
    pub subtitle: ComputedStyle,
    pub headings: [ComputedStyle; 6],
    pub verse: ComputedStyle,
    pub cite: ComputedStyle,
    pub cite_subtitle: ComputedStyle,
    pub epigraph: ComputedStyle,
    pub poem: ComputedStyle,
    pub gap: f32,
    pub footer: ComputedStyle,
    pub note: ComputedStyle,
    pub sup_scale: f32,
    pub note_marker_weight: u16,
    pub code_scale: f32,
}

impl Defaults {
    pub(crate) fn new(params: &LayoutParams) -> Self {
        let style = ReaderStyle {
            font_size: params.font_size,
            line_height: params.line_height / params.font_size,
            note_line_height: if params.note_line_height > 0.0 {
                params.note_line_height / (params.font_size * params.scale_note)
            } else {
                params.line_height / params.font_size
            },
            heading_scale: params.scale_heading,
            note_scale: params.scale_note,
            verse_scale: params.scale_verse,
            root_size: params.root_font_size,
        };
        let theme = style.theme_css("inherit", "inherit", "inherit");
        let mut resolver = Resolver::new(&[BASE_CSS, &theme, FOOT_CSS], style.root(), "");
        let mut role = |tag: &str, classes: &str| {
            resolver.resolve(
                &[NodeKey {
                    tag,
                    classes,
                    id: "",
                }],
                params.col_width,
                false,
            )
        };
        let body = role("p", "");
        let subtitle = role("p", "subtitle");
        let mut headings = [body; 6];
        for (i, heading) in headings.iter_mut().enumerate() {
            *heading = role(&format!("h{}", i + 1), "");
            heading.font_family = HEADING_FAMILY;
        }
        let mut verse = role("p", "verse");
        verse.font_family = VERSE_FAMILY;
        let cite = role("p", "in-cite");
        let cite_subtitle = role("p", "subtitle in-cite");
        let epigraph = role("div", "epigraph");
        let poem = role("div", "poem");
        let gap = role("div", "empty-line").height.unwrap_or(0.0);
        let footer = role("div", "kavi-foot");
        let sup_scale = role("sup", "").font_size / params.font_size;
        let code_scale = role("code", "").font_size / params.font_size;
        let note_chain = [
            NodeKey {
                tag: "div",
                classes: "kavi-foot",
                id: "",
            },
            NodeKey {
                tag: "p",
                classes: "note",
                id: "",
            },
        ];
        let mut note = resolver.resolve(&note_chain, params.col_width, true);
        let note_marker_weight = resolver
            .resolve(
                &[
                    note_chain[0],
                    note_chain[1],
                    NodeKey {
                        tag: "sup",
                        classes: "note-num",
                        id: "",
                    },
                ],
                params.col_width,
                true,
            )
            .weight;
        note.font_family = NOTE_FAMILY;
        Self {
            body,
            subtitle,
            headings,
            verse,
            cite,
            cite_subtitle,
            epigraph,
            poem,
            gap,
            footer,
            note,
            sup_scale,
            note_marker_weight,
            code_scale,
        }
    }
}
