//! Terminal overlay gestures only; no pointer stream or user content.

/// Validate one anonymous gesture outcome before using the shared recorder.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn record(panel: Option<&str>, reason: &str, distance: f64) {
    if !matches!(panel, Some("settings" | "library"))
        || !matches!(
            reason,
            "committed"
                | "cancelled"
                | "capture"
                | "direction"
                | "multitouch"
                | "short"
                | "tap"
                | "resize"
                | "hidden"
                | "motion"
                | "unmounted"
        )
        || !distance.is_finite()
        || distance < 0.0
    {
        super::record(super::Event::BrowserObservationRejected);
        return;
    }
    super::record(super::Event::OverlayDismiss {
        panel: panel.unwrap_or_default().to_owned(),
        reason: reason.to_owned(),
        distance,
    });
}
