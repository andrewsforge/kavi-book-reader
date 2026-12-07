//! Character-to-glyph agreement of every Unicode subtable a renderer may select.

use super::text::{self, WORDS};
use ttf_parser::{cmap, Face};

/// One bit per code point below the repertoire bound. A bit is set only when every
/// Unicode subtable maps the character to the same nonzero glyph with a horizontal advance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Coverage(Vec<u64>);

impl Coverage {
    /// Whether the face renders the character itself.
    pub(super) fn contains(&self, character: char) -> bool {
        let code = character as usize;
        self.0
            .get(code / 64)
            .is_some_and(|word| word & (1 << (code % 64)) != 0)
    }

    fn set(&mut self, character: char) {
        let code = character as usize;
        if let Some(word) = self.0.get_mut(code / 64) {
            *word |= 1 << (code % 64);
        }
    }

    fn clear(&mut self, character: char) {
        let code = character as usize;
        if let Some(word) = self.0.get_mut(code / 64) {
            *word &= !(1 << (code % 64));
        }
    }
}

/// Coverage of the whole repertoire and the glyph ID of each covered character.
/// `None` rejects a face without a usable Unicode subtable or with a malformed one.
pub(super) fn agree(face: &Face) -> Option<(Coverage, Vec<u16>)> {
    let table = face.tables().cmap.as_ref()?;
    let mut subtables: Vec<cmap::Subtable> = Vec::with_capacity(usize::from(table.subtables.len()));
    for index in 0..table.subtables.len() {
        let subtable = table.subtables.get(index)?;
        if !subtable.is_unicode()
            || matches!(subtable.format, cmap::Format::UnicodeVariationSequences(_))
        {
            continue;
        }
        if matches!(subtable.format, cmap::Format::MixedCoverage) {
            return None;
        }
        subtables.push(subtable);
    }
    if subtables.is_empty() {
        return None;
    }
    let glyphs = u32::from(face.number_of_glyphs());
    let mut coverage = Coverage(vec![0; WORDS]);
    let mut inputs: Vec<u16> = Vec::with_capacity(192);
    for character in text::codepoints() {
        let mut found = subtables
            .iter()
            .map(|subtable| subtable.glyph_index(u32::from(character)));
        let first = found.next()?;
        // A renderer may select any subtable; disagreement cannot be certified.
        if !found.all(|other| other == first) {
            continue;
        }
        let Some(glyph) = first else {
            continue;
        };
        if u32::from(glyph.0) >= glyphs || face.glyph_hor_advance(glyph).is_none() {
            continue;
        }
        coverage.set(character);
        inputs.push(glyph.0);
    }
    // The renderer draws a no-break space with the ordinary space glyph.
    if !coverage.contains('\u{20}') {
        coverage.clear('\u{a0}');
    }
    Some((coverage, inputs))
}
