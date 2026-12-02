//! Measured source-addressed units of a table's vertical flow.

/// A whole rowspan group or a progressing cell-text range within an oversized group.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct TablePart {
    /// First descendant atom, including the row marker for a whole row group.
    pub start: u32,
    /// Exclusive end of the source range; independent of visual header repetition.
    pub end: u32,
    /// Row height without the table's shared border frame or outer margins.
    pub height: f32,
    /// Repeated-header height when this unit starts a new table fragment.
    pub repeat: f32,
    /// Original note references in this range, excluding presentation copies.
    pub notes: Vec<String>,
}

impl TablePart {
    pub(super) fn is_valid(&self) -> bool {
        self.start < self.end
            && [self.height, self.repeat]
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
    }
}
