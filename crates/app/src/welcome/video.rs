//! Embedded welcome media with byte ranges for native browser video decoding.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use dioxus::desktop::{use_asset_handler, wry::http};
#[cfg(any(target_os = "android", target_os = "ios"))]
use dioxus::mobile::{use_asset_handler, wry::http};

/// Silent, optimized copy of the owner-supplied movie.
pub const VIDEO_URL: &str = "/kavi-welcome/rishi.mp4";
/// Matching first frame, also used when motion is disabled or playback fails.
pub const POSTER_URL: &str = "/kavi-welcome/rishi.webp";
const VIDEO: &[u8] = include_bytes!("../../../../pics/rishi-welcome.mp4");
const POSTER: &[u8] = include_bytes!("../../../../pics/rishi-welcome.webp");

/// Inject bounded media transitions only into explicit release diagnostics.
#[cfg(feature = "perf_metrics")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn observed_playback(script: &str) -> String {
    let mut script = script.to_owned();
    for phase in [
        "attached", "playing", "paused", "released", "fallback", "detached",
    ] {
        script = script.replace(
            &format!("/* observe:{phase} */"),
            &format!("window.dispatchEvent(new CustomEvent('kavi:performance',{{detail:{{kind:'welcome_media',source:String(welcomeOwner),phase:'{phase}',accepted:!!allowed(),duration_us:0}}}}));"),
        );
    }
    script
}

/// Register the welcome-only route in the owning App scope.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn install() {
    use_asset_handler("kavi-welcome", move |request, responder| {
        match response(&request) {
            Ok(response) => responder.respond(response),
            Err(error) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(%error, "Welcome media response failed");
                let mut response = http::Response::new(error.to_string().into_bytes());
                *response.status_mut() = http::StatusCode::INTERNAL_SERVER_ERROR;
                responder.respond(response);
            }
        }
    });
}

/// Serve only the two embedded assets, borrowing their immutable bytes.
///
/// GET supports a single closed, open-ended or suffix byte range. Android `WebView`
/// skips the requested prefix in the intercepted stream itself, so that platform
/// receives the prefix through the range end, not an already-skipped body.
/// HEAD returns
/// metadata without a body. Unsatisfiable ranges return 416; unknown paths and
/// other methods return 404 and 405. No filesystem or network work is performed.
///
/// # Errors
/// Returns an HTTP construction error if a response header cannot be encoded.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
fn response(
    request: &http::Request<Vec<u8>>,
) -> Result<http::Response<&'static [u8]>, http::Error> {
    let (mime, bytes) = match request.uri().path() {
        VIDEO_URL => ("video/mp4", VIDEO),
        POSTER_URL => ("image/webp", POSTER),
        _ => return http::Response::builder().status(404).body(&[]),
    };
    if request.method() != http::Method::GET && request.method() != http::Method::HEAD {
        return http::Response::builder()
            .status(405)
            .header("Allow", "GET, HEAD")
            .body(&[]);
    }
    let length = bytes.len();
    let mut builder = http::Response::builder()
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    if request.method() == http::Method::HEAD {
        return builder.header("Content-Length", length).body(&[]);
    }
    if let Some(value) = request.headers().get("Range") {
        let range = value
            .to_str()
            .ok()
            .and_then(|value| byte_range(value, length));
        let Some(range) = range else {
            return builder
                .status(416)
                .header("Content-Range", format!("bytes */{length}"))
                .header("Content-Length", 0)
                .body(&[]);
        };
        builder = builder
            .status(206)
            .header(
                "Content-Range",
                format!("bytes {}-{}/{length}", range.start, range.end - 1),
            )
            .header("Content-Length", range.len());
        // Android's intercepted InputStream applies the Range start once more.
        // Retain that prefix here; other WebViews consume the exact response body.
        #[cfg(target_os = "android")]
        let body = &bytes[..range.end];
        #[cfg(not(target_os = "android"))]
        let body = &bytes[range];
        return builder.body(body);
    }
    builder.header("Content-Length", length).body(bytes)
}

fn byte_range(value: &str, length: usize) -> Option<std::ops::Range<usize>> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let suffix = end.parse::<usize>().ok()?;
        return (suffix > 0).then(|| length.saturating_sub(suffix)..length);
    }
    let start = start.parse::<usize>().ok()?;
    let end = if end.is_empty() {
        length
    } else {
        end.parse::<usize>().ok()?.min(length - 1) + 1
    };
    (start < end && start < length).then_some(start..end)
}
