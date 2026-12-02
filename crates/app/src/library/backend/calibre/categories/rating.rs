//! Exact half-star scores and Calibre's coarser built-in rating search buckets.

use crate::library::backend::calibre::error::Error;
use serde::{Deserialize, Serialize};

/// Stored half-star units, validated independently of category row IDs and star labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub struct Rating(u8);

impl TryFrom<u8> for Rating {
    type Error = Error;

    fn try_from(units: u8) -> Result<Self, Error> {
        if units <= 10 {
            Ok(Self(units))
        } else {
            Err(Error::Compatibility)
        }
    }
}

impl Rating {
    /// Decode the ajax/book 0..5 numeric score without rounding away half stars.
    /// Returns None for absent, nonfinite or non-half-star values; never guesses a score.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "half-star units are exactly representable; approximate scores must be rejected"
    )]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn from_stars(stars: f64) -> Option<Self> {
        (0..=10_u8)
            .find(|units| f64::from(*units) / 2.0 == stars)
            .map(Self)
    }

    /// Numeric UI data, not a category identity.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn label(self) -> String {
        let suffix = if self.0.is_multiple_of(2) { "" } else { ".5" };
        format!("{}{suffix} ★", self.0 / 2)
    }

    /// Calibre's built-in rating search floors stored units; metadata must refine it.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn bucket_query(self) -> String {
        format!("rating:={}", self.0 / 2)
    }

    ebook_engine::traceable_const! {
    /// Whether two exact scores share that server search bucket.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
    pub fn same_bucket(self, other: Self) -> bool {
        self.0 / 2 == other.0 / 2
    }
    }

    ebook_engine::traceable_const! {
    /// Zero is an unrated record, never a Rating category value.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
    pub fn rated(self) -> bool {
        self.0 > 0
    }
    }
}
