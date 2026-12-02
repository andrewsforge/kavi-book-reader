//! Browser measurement primitives of the native reader.
//!
//! [`units`] owns the reusable complete-unit and paragraph-strut measurer used
//! on the layout request's retained channel; [`inspection`] is the manually
//! invoked debug inspection of text units and lines in the mounted reader.

#[cfg(all(debug_assertions, feature = "trace_logs"))]
pub(crate) mod inspection;
pub mod units;
