//! Optional output of the shared semantic visitor; source indexing remains active.

pub(super) struct Output {
    text: String,
    enabled: bool,
}

impl Output {
    pub(super) fn prefixed(prefix: &str) -> Self {
        Self {
            text: prefix.to_owned(),
            enabled: true,
        }
    }
    pub(super) const fn new(enabled: bool) -> Self {
        Self {
            text: String::new(),
            enabled,
        }
    }
    pub(super) const fn is_enabled(&self) -> bool {
        self.enabled
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    pub(super) const fn len(&self) -> usize {
        self.text.len()
    }
    pub(super) fn push(&mut self, value: char) {
        if self.enabled {
            self.text.push(value);
        }
    }
    pub(super) fn push_str(&mut self, value: &str) {
        if self.enabled {
            self.text.push_str(value);
        }
    }
    pub(super) fn as_mut(&mut self) -> Option<&mut String> {
        self.enabled.then_some(&mut self.text)
    }
    pub(super) fn into_string(self) -> String {
        self.text
    }
}
