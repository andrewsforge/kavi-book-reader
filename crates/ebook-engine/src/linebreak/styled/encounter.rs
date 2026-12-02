//! Authored face demand for one encountered compatibility block.

use std::collections::HashMap;

use super::{has_text, inline_faces, FaceKey, FaceReq, StyleEngine};
use crate::dom::Block;

impl StyleEngine<'_> {
    pub(in crate::linebreak) fn faces_for(
        &mut self,
        block: &Block,
        fragment: u32,
        sup_scale: f32,
        code_scale: f32,
    ) -> Vec<FaceReq> {
        let mut pending = vec![block];
        let mut counts: HashMap<FaceKey, usize> = HashMap::new();
        while let Some(block) = pending.pop() {
            let Block::Styled { key, inner } = block else {
                continue;
            };
            let style = self.block_style(fragment, key, has_text(inner));
            if style.display_none {
                continue;
            }
            if let Block::Cite(children) = &**inner {
                pending.extend(children.iter().rev());
            }
            if let Block::Paragraph(inlines) | Block::Subtitle(inlines) = &**inner {
                inline_faces(
                    inlines,
                    style,
                    self.root.font_size,
                    sup_scale,
                    code_scale,
                    &mut counts,
                );
            }
            if !(style.font_family == 0
                && style.font_size.to_bits() == self.root.font_size.to_bits()
                && style.weight == 400
                && !style.italic
                && style.line_height.to_bits() == self.root.line_height.to_bits())
            {
                counts
                    .entry((
                        style.font_family,
                        style.font_size.to_bits(),
                        style.weight,
                        style.italic,
                        style.line_height.to_bits(),
                    ))
                    .or_insert(1);
            }
        }
        let mut keys: Vec<_> = counts.into_keys().collect();
        keys.sort_unstable();
        keys.into_iter()
            .map(|(family, size, weight, italic, line)| FaceReq {
                family: if family == super::super::roles::MONOSPACE_FAMILY {
                    crate::style::reader::CODE_FAMILY.to_owned()
                } else {
                    self.diag
                        .families
                        .get(usize::from(family))
                        .cloned()
                        .unwrap_or_default()
                },
                family_idx: family,
                size: f32::from_bits(size),
                weight,
                italic,
                line_height: f32::from_bits(line) / f32::from_bits(size),
                glyphs: None,
                line_box: true,
            })
            .collect()
    }
}
