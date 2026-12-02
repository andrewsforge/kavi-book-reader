//! Authenticated visible-cover work, bounded independently from metadata navigation.

use super::{client::session::Session, error::Error, metadata::Record};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::Cursor;
use tokio::sync::Semaphore;

static COVERS: Semaphore = Semaphore::const_new(4);

/// Bounded physical-pixel request derived from the actual cover box and browser density.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// Resolve CSS geometry without fabricating a preset thumbnail size.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite positive values clamped to the bounded pixel range"
    )]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn from_css(width: f64, height: f64, ratio: f64) -> Option<Self> {
        if !width.is_finite()
            || !height.is_finite()
            || !ratio.is_finite()
            || width <= 0.0
            || height <= 0.0
            || !(0.5..=8.0).contains(&ratio)
        {
            return None;
        }
        Some(Self {
            width: (width * ratio).ceil().clamp(1.0, 1536.0) as u32,
            height: (height * ratio).ceil().clamp(1.0, 1536.0) as u32,
        })
    }
}

/// Read and downscale one visible preview, never a whole book or an untrusted CSS URL.
///
/// # Errors
/// Reports source access, response bounds, invalid image data or decode limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn fetch(
    session: &Session,
    record: &Record,
    size: Size,
) -> Result<Option<String>, Error> {
    let Some(link) = &record.thumbnail else {
        return Ok(None);
    };
    let permit = COVERS.acquire().await.map_err(|_| Error::Connection)?;
    let mut session = session.fork();
    let mut url = session.resolve(link)?;
    // The verified Calibre thumbnail API accepts a physical box plus aspect-preserving fill.
    // Never request the default 60x80 image or a book-format acquisition route.
    url.set_query(None);
    url.query_pairs_mut()
        .append_pair("sz", &format!("{}x{}", size.width, size.height))
        .append_pair("fill", "1");
    let (bytes, mime) = session.bytes(url, 524_288).await?;
    if !matches!(
        mime.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif"
    ) {
        return Err(Error::Compatibility);
    }
    tokio::task::spawn_blocking(move || {
        // Cancellation may drop the async waiter; the running decoder still owns its slot.
        let _permit = permit;
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| Error::Compatibility)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(16_777_216);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| Error::Compatibility)?.to_rgb8();
        let mut output = Vec::with_capacity(8192);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 90)
            .encode_image(&image)
            .map_err(|_| Error::Compatibility)?;
        Ok(Some(format!(
            "data:image/jpeg;base64,{}",
            STANDARD.encode(output)
        )))
    })
    .await
    .map_err(|_| Error::Compatibility)?
}
