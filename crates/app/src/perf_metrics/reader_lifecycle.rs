//! Bounded, path-free observations from the current reader owner.

/// Identity and geometry of one lifecycle transition; no source text or paths.
#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Telemetry captures independent owner and visibility flags, not a domain state machine"
)]
pub struct State {
    document: f64,
    epoch: u64,
    generation: Option<String>,
    visible: bool,
    focused: bool,
    foreground: bool,
    cold: bool,
    waiting: bool,
    settling: bool,
    has_native: bool,
    has_ticket: bool,
    shown: Option<u64>,
    reader_page: u64,
    viewport: [f64; 2],
    host: [f64; 2],
    previous_host: [f64; 2],
    changed: Vec<usize>,
}

pub(super) fn record(phase: &str, source: Option<&str>, duration_us: f64, state: State) {
    if !matches!(
        phase,
        "recover"
            | "visible"
            | "hidden"
            | "kept"
            | "invalidate"
            | "cover_on"
            | "cover_off"
            | "request"
            | "defer"
    ) || !state.document.is_finite()
        || state.changed.len() > 24
        || state.changed.iter().any(|index| *index > 24)
        || !state
            .viewport
            .iter()
            .chain(state.host.iter())
            .chain(state.previous_host.iter())
            .all(|value| value.is_finite() && *value >= 0.0)
        || state
            .generation
            .as_ref()
            .is_some_and(|id| id.len() > 20 || !id.bytes().all(|c| c.is_ascii_digit()))
    {
        super::record(super::Event::BrowserObservationRejected);
        return;
    }
    super::record(super::Event::ReaderLifecycle {
        phase: phase.into(),
        source: source.and_then(|value| value.parse().ok()),
        duration_us,
        state,
    });
}
