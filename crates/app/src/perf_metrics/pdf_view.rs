//! Validation of bounded PDF geometry observations from the executing renderer.

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct Observation {
    page: u32,
    rect: [f64; 4],
    width: f64,
    height: f64,
    scale: f64,
    cache_hit: Option<bool>,
}

pub(super) fn record(phase: &str, duration_us: f64, row: &Observation) -> bool {
    if !matches!(phase, "bounds" | "render")
        || row.page == 0
        || !row.rect.iter().all(|v| v.is_finite())
        || row.rect[2] <= row.rect[0]
        || row.rect[3] <= row.rect[1]
        || ![row.width, row.height, row.scale]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
    {
        return false;
    }
    super::record(super::Event::PdfView {
        phase: phase.to_owned(),
        page: row.page,
        rect: row.rect,
        width: row.width,
        height: row.height,
        scale: row.scale,
        cache_hit: row.cache_hit,
        duration_us,
    });
    true
}
