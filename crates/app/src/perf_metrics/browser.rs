//! App-owned browser observation parsing and channel lifetime.

use super::{overlay_dismiss, pdf_view, platform, reader_lifecycle, record, Event};

/// Record internally timed browser navigation/contents observations.
/// Invalid or non-finite observations are rejected without recording content.
/// Unsupported kinds/phases and invalid durations emit a rejection record.
///
/// # Errors
/// Returns a deserialization error for malformed JSON or observation fields.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "One validated routing table for typed browser observations"
)]
pub fn browser(json: &str) -> Result<(), serde_json::Error> {
    #[derive(serde::Deserialize)]
    struct Observation {
        #[serde(default)]
        source: Option<String>,
        kind: String,
        duration_us: f64,
        #[serde(default)]
        accepted: bool,
        #[serde(default)]
        entries: usize,
        #[serde(default)]
        columns: usize,
        #[serde(default)]
        prepared: usize,
        #[serde(default)]
        hosts: usize,
        #[serde(default)]
        full_source: bool,
        #[serde(default)]
        phase: String,
        #[serde(default)]
        bytes: usize,
        #[serde(default)]
        distance: f64,
        #[serde(flatten)]
        pdf: pdf_view::Observation,
        #[serde(flatten)]
        lifecycle: reader_lifecycle::State,
    }
    let row: Observation = serde_json::from_str(json)?;
    if row.duration_us.is_finite() && row.duration_us >= 0.0 {
        match row.kind.as_str() {
            #[cfg(target_os = "android")]
            "update_check" => crate::app_update::observations::discovery::request(),
            #[cfg(target_os = "android")]
            "reading_checkpoint" => crate::app_update::checkpoint::request_diagnostics(),
            "overlay_dismiss" => {
                overlay_dismiss::record(row.source.as_deref(), &row.phase, row.distance);
            }
            "welcome_media" => {
                if let (Some(owner), true) = (
                    row.source.as_deref().and_then(|value| value.parse().ok()),
                    matches!(
                        row.phase.as_str(),
                        "attached" | "playing" | "paused" | "released" | "fallback" | "detached"
                    ),
                ) {
                    record(Event::WelcomeMedia {
                        owner,
                        phase: row.phase,
                        eligible: row.accepted,
                    });
                } else {
                    record(Event::BrowserObservationRejected);
                }
            }
            "reader_lifecycle" => reader_lifecycle::record(
                &row.phase,
                row.source.as_deref(),
                row.duration_us,
                row.lifecycle,
            ),
            "image_hold"
                if matches!(
                    row.phase.as_str(),
                    "opened"
                        | "released"
                        | "cancelled"
                        | "moved"
                        | "scroll"
                        | "source"
                        | "resize"
                        | "multitouch"
                        | "modal"
                ) && row.distance.is_finite()
                    && row.distance >= 0.0 =>
            {
                record(Event::ImageHold {
                    outcome: row.phase,
                    distance: row.distance,
                    duration_us: row.duration_us,
                });
            }
            "page_gesture"
                if row.phase == "released"
                    && matches!(row.source.as_deref(), Some("next" | "prev" | "none"))
                    && row.distance.is_finite()
                    && row.distance >= 0.0 =>
            {
                record(Event::PageGesture {
                    direction: row.source.filter(|value| value != "none"),
                    outcome: row.phase,
                    page: row.entries,
                    columns: row.columns,
                    distance: row.distance,
                    duration_us: row.duration_us,
                });
            }
            "pdf_view" if pdf_view::record(&row.phase, row.duration_us, &row.pdf) => {}
            "library_gesture"
                if matches!(row.phase.as_str(), "accepted" | "released" | "cancelled")
                    && row.distance.is_finite()
                    && row.distance >= 0.0 =>
            {
                record(Event::LibraryGesture {
                    outcome: row.phase,
                    distance: row.distance,
                    duration_us: row.duration_us,
                });
            }
            "pointer_turn" => record(Event::PointerTurn {
                source: row.source.and_then(|value| value.parse().ok()),
                duration_us: row.duration_us,
                accepted: row.accepted,
            }),
            "reader_dom" => record(Event::ReaderDom {
                source: row.source.and_then(|value| value.parse().ok()),
                columns: row.columns,
                prepared: row.prepared,
                hosts: row.hosts,
                full_source: row.full_source,
            }),
            "measurement" if matches!(row.phase.as_str(), "hosts" | "text" | "table_units") => {
                record(Event::Measurement {
                    source: row.source.and_then(|value| value.parse().ok()),
                    phase: row.phase,
                    entries: row.entries,
                    bytes: row.bytes,
                    duration_us: row.duration_us,
                    accepted: row.accepted,
                });
            }
            "navigation" => record(Event::Navigation {
                source: row.source.and_then(|value| value.parse().ok()),
                duration_us: row.duration_us,
                accepted: row.accepted,
            }),
            "search" => record(Event::Search {
                source: row.source.and_then(|value| value.parse().ok()),
                duration_us: row.duration_us,
                matches: row.entries,
                accepted: row.accepted,
            }),
            "scroll_images" => record(Event::ScrollImages {
                source: row.source.and_then(|value| value.parse().ok()),
                duration_us: row.duration_us,
                images: row.entries,
                accepted: row.accepted,
            }),
            _ => record(Event::BrowserObservationRejected),
        }
    } else {
        record(Event::BrowserObservationRejected);
    }
    Ok(())
}

/// Register one App-owned diagnostic stream for both paged and scroll reading.
/// It records the origin captured by the timer even if that operation is cancelled.
/// The diagnostic finish command requests the platform's normal window close;
/// only the resulting event-loop shutdown drains and closes the recorder.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_browser() {
    dioxus::prelude::use_future(|| async {
        let mut eval = dioxus::prelude::document::eval(
            "if(window.__kaviBrowserMetricsStop)window.__kaviBrowserMetricsStop();\n\
             var channel=dioxus;\n\
             var send=function(event){channel.send(JSON.stringify(event.detail));};\n\
             window.__kaviFinishPerformanceRun=function(){channel.send('finish');};\n\
             window.__kaviBrowserMetricsStop=function(){window.removeEventListener('kavi:performance',send);delete window.__kaviFinishPerformanceRun;channel.send('');};\n\
             window.addEventListener('kavi:performance',send);"
        );
        while let Ok(row) = eval.recv::<String>().await {
            if row == "finish" {
                platform::window().close();
                break;
            }
            if row.is_empty() {
                break;
            }
            if browser(&row).is_err() {
                record(Event::BrowserObservationRejected);
            }
        }
    });
}
