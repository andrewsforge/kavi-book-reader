//! Validation of a completed-result candidate by the running calculation.
//!
//! This is the ordinary comparison path, not direct trusted snapshot restoration.
//! The progressive cursor recomputes every page from the document beginning and
//! measures each encountered input. Finalized pages must equal the candidate's
//! first records; any difference discards the candidate. Complete units are
//! verified only by their current measurement, so the candidate is confirmed
//! at EOF, when every page and every measured input has been compared.

use crate::pagination_cache::{Completed, Lookup, Measured};
use ebook_engine::paginate::Page;

/// The looked-up candidate while its records are unverified.
pub(super) struct Candidate {
    record: Option<Completed>,
    writable: bool,
}

impl Candidate {
    /// Missing and corrupt entries leave no candidate but permit the later write;
    /// unavailable storage permits neither, so it is not retried.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn new(lookup: Lookup<Completed>) -> Self {
        match lookup {
            Lookup::Hit(record) => Self {
                record: Some(record),
                writable: true,
            },
            Lookup::Missing | Lookup::Corrupt => Self {
                record: None,
                writable: true,
            },
            Lookup::Unavailable => Self {
                record: None,
                writable: false,
            },
        }
    }

    /// Whether a recomputed completed result may be written back.
    pub(super) const fn writable(&self) -> bool {
        self.writable
    }

    /// Compare the recomputed finalized pages with the candidate's first
    /// records; a difference discards the candidate.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn verify_prefix(&mut self, generation: u64, pages: &[Page]) {
        let Some(record) = &self.record else {
            return;
        };
        let first_difference = record
            .pages
            .iter()
            .zip(pages)
            .position(|(cached, current)| cached != current);
        let verified = record.pages.len() >= pages.len() && first_difference.is_none();
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            generation,
            pages = pages.len(),
            verified,
            first_difference,
            "Completed candidate prefix compared"
        );
        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
        let _ = generation;
        if !verified {
            self.record = None;
        }
    }

    /// Compare the result recomputed to EOF with the candidate; an identical
    /// record with identical measured inputs is kept as stored.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn settle(&mut self, generation: u64, measured: &Measured, pages: &[Page]) -> bool {
        // Release builds without metrics compile every observation of it away.
        let _ = generation;
        let Some(record) = self.record.take() else {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::CacheValidation {
                generation,
                hit: false,
                pages: pages.len(),
            });
            return false;
        };
        let same = record.measured == *measured && record.pages == pages;
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            generation,
            hit = same,
            pages = pages.len(),
            "Rust completed cache validation"
        );
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::CacheValidation {
            generation,
            hit: same,
            pages: record.pages.len(),
        });
        same
    }
}

impl super::Layout<'_> {
    /// Every measured input of the completed calculation.
    pub(super) fn measured(&self) -> Measured {
        use std::hash::{Hash, Hasher};
        let mut struts: Vec<_> = self.struts.iter().collect();
        struts.sort_by(|left, right| left.0.ancestors.cmp(&right.0.ancestors));
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (context, strut) in struts {
            context.hash(&mut hasher);
            strut.ascent.to_bits().hash(&mut hasher);
            strut.descent.to_bits().hash(&mut hasher);
        }
        self.footer.map(f32::to_bits).hash(&mut hasher);
        let mut images: Vec<_> = self
            .images
            .iter()
            .map(|row| (row.note, row.element, row.width, row.above, row.below))
            .collect();
        images.sort_by_key(|row| (row.0, row.1));
        let mut tables: Vec<_> = self
            .tables
            .iter()
            .map(|table| crate::pagination_cache::table_record(&table.geometry, &self.note_ids))
            .collect();
        tables.sort_by_key(|table| (table.0, table.1));
        Measured {
            root_size: self.frame.root_size,
            units: self.metrics.len(),
            unit_digest: self.metrics.digest(),
            strut_digest: hasher.finish(),
            images,
            tables,
        }
    }
}
