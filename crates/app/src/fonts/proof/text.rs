//! Closed repertoire of the certified plain text and its script separation.

use super::cmap::Coverage;

/// Exclusive upper bound of the repertoire, in code points.
pub(super) const LIMIT: u32 = 0x2117;
/// The same bound rounded up to whole 64-bit coverage words.
pub(super) const WORDS: usize = (LIMIT as usize).div_ceil(64);

/// Canonically decomposable characters inside the admitted Cyrillic range
/// (Unicode `UnicodeData.txt`). Each one splits into a base letter and a combining
/// mark, so its NFC and NFD spellings reach the shaper as different sequences.
const DECOMPOSING: [char; 16] = [
    '\u{0400}', '\u{0401}', '\u{0403}', '\u{0407}', '\u{040c}', '\u{040d}', '\u{040e}', '\u{0419}',
    '\u{0439}', '\u{0450}', '\u{0451}', '\u{0453}', '\u{0457}', '\u{045c}', '\u{045d}', '\u{045e}',
];

/// A Basic Latin letter was met.
const LATIN: u8 = 1;
/// A Cyrillic letter was met.
const CYRILLIC: u8 = 2;

/// The three references the unit emitter writes; any other reference is not plain.
const ENTITIES: [(&str, char); 3] = [("&amp;", '&'), ("&lt;", '<'), ("&quot;", '"')];

/// Whether a plain unit is rendered by the face alone. Every character must be in
/// the closed repertoire and covered by the face, element shells and unknown
/// references are rejected, and letters of one unit must not mix Latin with Cyrillic.
pub(super) fn certified(inner: &str, coverage: &Coverage) -> bool {
    let mut rest = inner;
    let mut letters = 0;
    while let Some(at) = rest.bytes().position(|byte| byte == b'&' || byte == b'<') {
        let Some(found) = run(&rest[..at], coverage, letters) else {
            return false;
        };
        letters = found;
        rest = &rest[at..];
        let Some(&(entity, character)) =
            ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity))
        else {
            return false;
        };
        let Some(found) = accept(character, coverage, letters) else {
            return false;
        };
        letters = found;
        rest = &rest[entity.len()..];
    }
    run(rest, coverage, letters).is_some_and(|letters| letters != LATIN | CYRILLIC)
}

/// Every character of the closed repertoire, in code point order.
pub(super) fn codepoints() -> impl Iterator<Item = char> {
    (0..LIMIT)
        .filter_map(char::from_u32)
        .filter(|&character| stable(character))
}

/// Letter mask after one reference-free run, or `None` for an inadmissible character.
fn run(text: &str, coverage: &Coverage, letters: u8) -> Option<u8> {
    text.chars().try_fold(letters, |letters, character| {
        accept(character, coverage, letters)
    })
}

/// Letter mask after one character, or `None` for an inadmissible character.
fn accept(character: char, coverage: &Coverage, letters: u8) -> Option<u8> {
    if !stable(character) || !coverage.contains(character) {
        return None;
    }
    Some(match character {
        'A'..='Z' | 'a'..='z' => letters | LATIN,
        '\u{0400}'..='\u{045f}' => letters | CYRILLIC,
        _ => letters,
    })
}

/// Membership in the closed repertoire: printable ASCII, the no-break space,
/// guillemets, NFC/NFD-stable Cyrillic and the common Russian typography.
fn stable(character: char) -> bool {
    match character {
        '\u{0400}'..='\u{045f}' => !DECOMPOSING.contains(&character),
        '\u{20}'..='\u{7e}'
        | '\u{a0}'
        | '\u{ab}'
        | '\u{bb}'
        | '\u{2013}'
        | '\u{2014}'
        | '\u{2018}'
        | '\u{2019}'
        | '\u{201c}'
        | '\u{201d}'
        | '\u{2026}'
        | '\u{2116}' => true,
        _ => false,
    }
}
