//! Process-local source coordinates built by the semantic HTML visitor.
//!
//! Index the normalized document once with [`crate::html::index_only`]. Addresses
//! retain the reader's flattened body blocks and descendant atoms. They belong
//! to that immutable payload, not to a file or a persisted history record.

pub mod address;
mod builder;
pub mod index;
pub mod text;

pub use address::{Address, Scope, SourceRange};
pub(crate) use builder::{atomizable, Builder};
pub use index::{Atom, AtomKind, Element, Link, SourceBlock, SourceIndex, TextRun};
