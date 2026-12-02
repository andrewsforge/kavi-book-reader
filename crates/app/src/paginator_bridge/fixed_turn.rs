//! Fixed-layout page-turn acknowledgement channel.
//!
//! The JS request owner (`paginator_anim.rs`) sends `{turn, target}` for every
//! committed fixed turn; `target` is the absolute page the visual already shows.
//! Rust validates the current document and the target against the known page
//! count, records the authoritative page and replies with the same turn id, the
//! actual page and an outcome (`applied`, `rejected`, `cancelled`) through
//! `Eval::send`, which the JS side receives with `dioxus.recv()` and hands to
//! `kaviTurnAck`. A duplicate turn id replays the recorded outcome without
//! advancing again; a request from another document is `cancelled`.

use dioxus::prelude::*;

use crate::book_loader::LoadedBook;
use crate::pdf_reader;

/// Channel script: forwards `{turn, target}` and pumps replies into `kaviTurnAck`.
///
/// The script body is awaited at top level: dioxus-desktop closes the query as
/// soon as the script's promise resolves, so the receive loop must be the script's
/// own continuation, not a detached task. The explicit stop wakes the loop with a
/// `null` sentinel pushed into the channel's own rust→js queue (`rustSend(null)`)
/// and ends the native side with an empty message.
const CHANNEL_JS: &str = r"
if (window.__kaviPdfTurnStop) { window.__kaviPdfTurnStop(); }
var stopped = false;
var channel = dioxus;
window.__kaviPdfTurn = function(request) { if (!stopped) { channel.send(JSON.stringify(request)); } };
window.__kaviPdfTurnStop = function() {
  stopped = true;
  window.__kaviPdfTurn = null;
  window.__kaviPdfTurnStop = null;
  if (window.kaviTurnReset) { window.kaviTurnReset(); }
  channel.rustSend(null);
  channel.send('');
};
while (!stopped) {
  var ack = await channel.recv();
  if (stopped || ack == null) { break; }
  if (window.kaviTurnAck) { window.kaviTurnAck(ack); }
}
";

/// One committed fixed turn reported by the JS owner.
#[derive(serde::Deserialize)]
struct TurnRequest {
    turn: u64,
    target: u32,
}

/// Correlated native result for one turn id.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Applied,
    Rejected,
    Cancelled,
}

#[derive(serde::Serialize)]
struct Ack {
    turn: u64,
    page: u32,
    outcome: Outcome,
}

ebook_engine::traceable_const! {
/// Debug-only trace of a turn decision; compiled out of release and feature-off builds.
#[allow(unused_variables, reason = "release builds compile the trace away")]
fn trace_turn(turn: u64, target: u32, page: u32, outcome: Outcome, replay: bool) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(turn, target, page, ?outcome, replay, "fixed turn");
}
}

/// Register the fixed-turn channel for the currently loaded fixed document.
///
/// The channel is bound to the document identity captured at registration; a
/// later document gets its own channel and the old one stops. Every request gets
/// exactly one correlated reply, even when no signal value changes.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn use_fixed_turn(
    loaded: Signal<LoadedBook>,
    mut fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
) -> Resource<()> {
    use_resource(move || async move {
        let book = loaded();
        let Some(bytes) = book.fixed_bytes() else {
            // A non-fixed (or no) book: stop the previous document's channel so a
            // late request or reply cannot reach a reader that no longer exists.
            document::eval("if (window.__kaviPdfTurnStop) { window.__kaviPdfTurnStop(); }");
            return;
        };
        drop(book);
        let mut eval = document::eval(CHANNEL_JS);
        let mut last: Option<(u64, Ack)> = None;
        while let Ok(message) = eval.recv::<String>().await {
            if message.is_empty() {
                break;
            }
            let Ok(request) = serde_json::from_str::<TurnRequest>(&message) else {
                // Not a turn request: the JS side only sends {turn, target}, so an
                // undecodable message has no owner to answer; trace and skip.
                trace_turn(0, 0, *fixed_page.peek(), Outcome::Cancelled, false);
                continue;
            };
            // Duplicate delivery of the same turn: replay the recorded outcome.
            if let Some((turn, ack)) = last.as_ref() {
                if *turn == request.turn {
                    trace_turn(request.turn, request.target, ack.page, ack.outcome, true);
                    let _ = eval.send(ack);
                    continue;
                }
            }
            let current = loaded
                .peek()
                .fixed_bytes()
                .is_some_and(|live| std::sync::Arc::ptr_eq(&live, &bytes));
            let total = *fixed_page_count.peek();
            let ack = if current {
                let page = pdf_reader::bridge::normalize_page(request.target, total);
                let outcome = if page == request.target && request.target >= 1 {
                    Outcome::Applied
                } else {
                    Outcome::Rejected
                };
                if page != *fixed_page.peek() {
                    fixed_page.set(page);
                }
                Ack {
                    turn: request.turn,
                    page,
                    outcome,
                }
            } else {
                Ack {
                    turn: request.turn,
                    page: *fixed_page.peek(),
                    outcome: Outcome::Cancelled,
                }
            };
            trace_turn(request.turn, request.target, ack.page, ack.outcome, false);
            let _ = eval.send(&ack);
            last = Some((request.turn, ack));
        }
    })
}
