//! One lazily decoded ZIP entry, including a cached read failure.

use std::io;
use std::sync::OnceLock;

pub(super) struct Entry {
    pub index: usize,
    contents: OnceLock<io::Result<Vec<u8>>>,
}

impl Entry {
    pub const fn new(index: usize) -> Self {
        Self {
            index,
            contents: OnceLock::new(),
        }
    }

    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    pub fn cached(&self) -> bool {
        self.contents.get().is_some()
    }

    pub fn read(&self, load: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<&[u8]> {
        match self.contents.get_or_init(load) {
            Ok(bytes) => Ok(bytes),
            // Errors are retained too: a corrupt member must not be inflated again.
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        }
    }
}
