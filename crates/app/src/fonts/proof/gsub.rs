//! Glyph closure of the parsed `GSUB` table over the certified repertoire glyphs.
//!
//! Every lookup is treated as enabled, which is a superset of the features the reader
//! sheets request. A lookup that this module cannot decide rejects the whole face.

use ttf_parser::{gsub, Face, GlyphId};

/// Closure passes; a face whose closure still grows is not certified.
const MAX_PASSES: usize = 16;
/// Lookups and subtables analysed for one face.
const MAX_LOOKUPS: usize = 512;
const MAX_SUBTABLES: usize = 2048;

/// Glyphs that the repertoire can reach, as a lookup input or an output.
struct State {
    /// Number of glyphs of the face.
    glyphs: usize,
    /// Membership flag per glyph ID.
    reachable: Vec<bool>,
    /// Member glyph IDs, in insertion order without duplicates.
    members: Vec<u16>,
}

impl State {
    fn new(glyphs: usize, inputs: &[u16]) -> Option<Self> {
        let mut state = Self {
            glyphs,
            reachable: vec![false; glyphs],
            members: Vec::with_capacity(inputs.len()),
        };
        state.extend(inputs)?;
        Some(state)
    }

    fn extend(&mut self, glyphs: &[u16]) -> Option<()> {
        for &glyph in glyphs {
            let slot = self.reachable.get_mut(usize::from(glyph))?;
            if !*slot {
                *slot = true;
                self.members.push(glyph);
            }
        }
        Some(())
    }

    /// Accept one reachable output: it must be a real glyph of the face.
    fn keep(&self, glyph: u16, added: &mut Vec<u16>) -> Option<()> {
        (glyph != 0 && usize::from(glyph) < self.glyphs).then(|| added.push(glyph))
    }

    fn is_reachable(&self, glyph: u16) -> bool {
        self.reachable
            .get(usize::from(glyph))
            .copied()
            .unwrap_or(false)
    }
}

/// Accept the face when every substitution reachable from `inputs` stays on a
/// nonzero in-range glyph. Unknown, unparsed or undecidable lookups reject it.
pub(super) fn agrees(face: &Face, inputs: &[u16]) -> Option<()> {
    let Some(table) = face.tables().gsub.as_ref() else {
        return Some(());
    };
    let lookups = &table.lookups;
    if usize::from(lookups.len()) > MAX_LOOKUPS {
        return None;
    }
    let mut state = State::new(usize::from(face.number_of_glyphs()), inputs)?;
    let mut budget = MAX_SUBTABLES;
    for _ in 0..MAX_PASSES {
        let mut added: Vec<u16> = Vec::new();
        for index in 0..lookups.len() {
            let subtables = lookups.get(index)?.subtables;
            for at in 0..subtables.len() {
                budget = budget.checked_sub(1)?;
                let subtable = subtables.get::<gsub::SubstitutionSubtable>(at)?;
                outputs(&subtable, &state, &mut added)?;
            }
        }
        if added.is_empty() {
            return Some(());
        }
        state.extend(&added)?;
    }
    None
}

/// Collect the outputs that one subtable can produce from the reachable glyphs.
fn outputs(
    subtable: &gsub::SubstitutionSubtable,
    state: &State,
    added: &mut Vec<u16>,
) -> Option<()> {
    match subtable {
        gsub::SubstitutionSubtable::Single(single) => {
            let coverage = single.coverage();
            for &glyph in &state.members {
                let Some(index) = coverage.get(GlyphId(glyph)) else {
                    continue;
                };
                let output = match single {
                    gsub::SingleSubstitution::Format1 { delta, .. } => {
                        glyph.wrapping_add_signed(*delta)
                    }
                    gsub::SingleSubstitution::Format2 { substitutes, .. } => {
                        substitutes.get(index)?.0
                    }
                };
                state.keep(output, added)?;
            }
        }
        gsub::SubstitutionSubtable::Multiple(multiple) => {
            for &glyph in &state.members {
                let Some(index) = multiple.coverage.get(GlyphId(glyph)) else {
                    continue;
                };
                let substitutes = multiple.sequences.get(index)?.substitutes;
                for at in 0..substitutes.len() {
                    state.keep(substitutes.get(at)?.0, added)?;
                }
            }
        }
        // The alternate a renderer picks is not modelled.
        gsub::SubstitutionSubtable::Alternate(alternate) => {
            if state
                .members
                .iter()
                .any(|&glyph| alternate.coverage.contains(GlyphId(glyph)))
            {
                return None;
            }
        }
        gsub::SubstitutionSubtable::Ligature(ligature) => {
            for &glyph in &state.members {
                let Some(index) = ligature.coverage.get(GlyphId(glyph)) else {
                    continue;
                };
                let set = ligature.ligature_sets.get(index)?;
                for at in 0..set.len() {
                    let candidate = set.get(at)?;
                    // Without every component in the text the ligature cannot form.
                    let complete = (0..candidate.components.len()).all(|at| {
                        candidate
                            .components
                            .get(at)
                            .is_some_and(|component| state.is_reachable(component.0))
                    });
                    if complete {
                        state.keep(candidate.glyph.0, added)?;
                    }
                }
            }
        }
        // Contextual lookups only condition the lookups above, which are all analysed.
        gsub::SubstitutionSubtable::Context(_) | gsub::SubstitutionSubtable::ChainContext(_) => {}
        gsub::SubstitutionSubtable::ReverseChainSingle(reverse) => {
            if state
                .members
                .iter()
                .any(|&glyph| reverse.coverage.contains(GlyphId(glyph)))
            {
                for at in 0..reverse.substitutes.len() {
                    state.keep(reverse.substitutes.get(at)?.0, added)?;
                }
            }
        }
    }
    Some(())
}
