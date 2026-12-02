//! Image fitting from measured boxes and nonzero inline baseline samples.

/// Preferred image dimensions and the actual available content box.
#[derive(Debug, serde::Deserialize)]
pub struct BoxInput {
    /// Content width and height before fitting.
    pub preferred: [f64; 2],
    /// Available content width and height after decoration costs.
    pub available: [f64; 2],
    /// Cover frames have a distinct paged/scroll height policy.
    pub mode: BoxMode,
}

/// Existing image frame policies shared by paged and scroll consumers.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxMode {
    /// Retain preferred size unless its explicit content box requires shrinking.
    Contain,
    /// Fill the page-sized cover frame; object-fit preserves painted aspect ratio.
    Cover,
    /// Fill the scroll width with a ratio-preserving cover frame.
    ScrollCover,
}

/// Width measurements for one complete inline terminal.
#[derive(Debug, serde::Deserialize)]
pub struct WidthInput {
    /// Advance with all image content dimensions zero, retaining text/decorations.
    pub fixed: f64,
    /// Advance with the preferred image content dimensions applied.
    pub full: f64,
    /// Actual containing content width after indentation.
    pub available: f64,
}

/// Measured line, image and inline-text edges relative to the same baseline marker.
#[derive(Debug, serde::Deserialize)]
pub struct Sample {
    /// Line extents above and below the baseline.
    pub line: [f64; 2],
    /// Image extents above and below the baseline, including image margins.
    pub images: Vec<[f64; 2]>,
    /// Zero-width text struts in inline ancestors, preserving their font line boxes.
    pub struts: Vec<[f64; 2]>,
}

/// One width-fitted terminal with its text floor and nonzero geometry branches.
#[derive(Debug, serde::Deserialize)]
pub struct Probe {
    /// Line extents with zero-sized images; this is only the fixed text floor.
    pub zero: [f64; 2],
    /// Measurement at full width-fitted size.
    pub full: Sample,
    /// Measurement at half of the width-fitted size.
    pub half: Sample,
}

/// Inline terminals sharing the existing paragraph-wide height constraint.
#[derive(Debug, serde::Deserialize)]
pub struct Group {
    /// Height capacity measured after the width fit.
    pub capacity: f64,
    /// Independent complete inline terminals in the paragraph.
    pub probes: Vec<Probe>,
    /// Actual extents from the first application, when browser rounding overflowed.
    #[serde(default)]
    pub verification: Option<Verification>,
}

/// One final browser observation used for a bounded rounding correction.
#[derive(Debug, serde::Deserialize)]
pub struct Verification {
    /// Previously selected scale relative to the width-fitted image sizes.
    pub scale: f64,
    /// Actual above/below extents in the original probe order.
    pub extents: Vec<[f64; 2]>,
}

/// A bounded measurement phase; no DOM or transport is used by the solver.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Request {
    /// Solve independent image frames and terminal widths together.
    Boxes {
        boxes: Vec<BoxInput>,
        widths: Vec<WidthInput>,
    },
    /// Solve common paragraph scales from measured nonzero baseline branches.
    Inline { groups: Vec<Group> },
}

/// Native sizes/scales applied by the browser before accepting actual extents.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Response {
    /// Final content boxes and first-phase inline scales in request order.
    Boxes {
        boxes: Vec<[f64; 2]>,
        widths: Vec<f64>,
    },
    /// One final scale per paragraph group.
    Inline { scales: Vec<f64> },
}

/// Invalid measured inputs or a context whose nonzero baseline samples disagree.
#[derive(Debug, Clone, Copy)]
pub enum Error {
    /// A geometry value is non-finite, negative where prohibited, or inconsistent.
    Geometry,
    /// Fixed text and decoration cannot fit in the supplied available box.
    Capacity,
    /// The measured half-size line is not represented by the captured branches.
    Baseline,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Geometry => "Invalid image fitting geometry",
            Self::Capacity => "Image container cannot hold its text and decoration",
            Self::Baseline => "Image baseline samples require additional constraints",
        })
    }
}
impl std::error::Error for Error {}

/// Compute image geometry using only captured numeric measurements.
///
/// Work is linear in the number of measured branches for each of 32 bounded native
/// scale iterations. All pixel values are CSS pixels; final DOM extents must be
/// measured and checked by the caller before publication.
///
/// # Errors
/// Rejects invalid boxes, unfit fixed content and inconsistent baseline samples.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn fit(request: &Request) -> Result<Response, Error> {
    match request {
        Request::Boxes { boxes, widths } => {
            let mut fitted = Vec::with_capacity(boxes.len());
            for image in boxes {
                valid_nonnegative(&image.preferred)?;
                valid_nonnegative(&image.available)?;
                let [w, h] = image.preferred;
                let [aw, ah] = image.available;
                fitted.push(if w == 0.0 || h == 0.0 {
                    [0.0, 0.0]
                } else {
                    match image.mode {
                        BoxMode::Contain => {
                            let scale = 1_f64.min(aw / w).min(ah / h);
                            [w * scale, h * scale]
                        }
                        BoxMode::Cover => [aw, ah],
                        BoxMode::ScrollCover => [aw, aw * h / w],
                    }
                });
                valid_nonnegative(fitted.last().ok_or(Error::Geometry)?)?;
            }
            let mut scales = Vec::with_capacity(widths.len());
            for width in widths {
                valid_nonnegative(&[width.fixed, width.full, width.available])?;
                if width.fixed > width.available {
                    return Err(Error::Capacity);
                }
                let variable = width.full - width.fixed;
                if variable < 0.0 {
                    return Err(Error::Geometry);
                }
                scales.push(if width.full <= width.available {
                    1.0
                } else {
                    (width.available - width.fixed) / variable
                });
            }
            Ok(Response::Boxes {
                boxes: fitted,
                widths: scales,
            })
        }
        Request::Inline { groups } => {
            let mut scales = Vec::with_capacity(groups.len());
            for group in groups {
                valid_nonnegative(&[group.capacity])?;
                for probe in &group.probes {
                    validate_probe(probe)?;
                }
                let padding = rounding_correction(group)?;
                let upper = group.verification.as_ref().map_or(1.0, |value| value.scale);
                if height(group, 0.0, &padding) > group.capacity {
                    return Err(Error::Capacity);
                }
                let scale = if height(group, upper, &padding) <= group.capacity {
                    upper
                } else {
                    let (mut low, mut high) = (0.0, upper);
                    for _ in 0..32 {
                        let middle = f64::midpoint(low, high);
                        if height(group, middle, &padding) <= group.capacity {
                            low = middle;
                        } else {
                            high = middle;
                        }
                    }
                    low
                };
                scales.push(scale);
            }
            Ok(Response::Inline { scales })
        }
    }
}

fn valid_nonnegative(values: &[f64]) -> Result<(), Error> {
    if values
        .iter()
        .all(|value| value.is_finite() && *value >= 0.0)
    {
        Ok(())
    } else {
        Err(Error::Geometry)
    }
}

fn validate_probe(probe: &Probe) -> Result<(), Error> {
    valid_nonnegative(&probe.zero)?;
    valid_nonnegative(&probe.full.line)?;
    valid_nonnegative(&probe.half.line)?;
    if probe.full.images.len() != probe.half.images.len()
        || probe.full.struts.len() != probe.half.struts.len()
        || probe
            .full
            .images
            .iter()
            .chain(&probe.half.images)
            .chain(&probe.full.struts)
            .chain(&probe.half.struts)
            .flatten()
            .any(|value| !value.is_finite())
    {
        return Err(Error::Geometry);
    }
    for axis in 0..2 {
        for (full, half) in probe
            .full
            .images
            .iter()
            .zip(&probe.half.images)
            .chain(probe.full.struts.iter().zip(&probe.half.struts))
        {
            if !(2.0 * (full[axis] - half[axis])).is_finite()
                || !(half[axis].mul_add(2.0, -full[axis])).is_finite()
            {
                return Err(Error::Geometry);
            }
        }
        if probe
            .full
            .images
            .iter()
            .zip(&probe.half.images)
            .any(|(full, half)| full[axis] < half[axis] - 0.0625)
            || probe
                .full
                .struts
                .iter()
                .zip(&probe.half.struts)
                .any(|(full, half)| {
                    full[axis] < half[axis] && half[axis] > probe.zero[axis] + 0.0625
                })
        {
            return Err(Error::Baseline);
        }
        // Sample checks allow coordinate quantization; final fit checks remain exact.
        if (extent(probe, axis, 0.5, 0.0) - probe.half.line[axis]).abs() > 0.0625 {
            return Err(Error::Baseline);
        }
    }
    Ok(())
}

fn extent(probe: &Probe, axis: usize, scale: f64, padding: f64) -> f64 {
    if scale == 0.0 || probe.full.line[axis] <= probe.zero[axis] || probe.full.images.is_empty() {
        return probe.zero[axis];
    }
    // Decreasing text edges are bounded by the measured zero-image text floor.
    let branches = probe.full.images.iter().zip(&probe.half.images).chain(
        probe
            .full
            .struts
            .iter()
            .zip(&probe.half.struts)
            .filter(|(full, half)| full[axis] >= half[axis]),
    );
    let peak = branches
        .clone()
        .map(|(full, _)| full[axis])
        .fold(f64::NEG_INFINITY, f64::max);
    let offset = probe.full.line[axis] - peak;
    branches.fold(probe.zero[axis], |value, (full, half)| {
        value.max((2.0 * (full[axis] - half[axis])).mul_add(
            scale,
            half[axis].mul_add(2.0, -full[axis]) + offset + padding,
        ))
    })
}

fn height(group: &Group, scale: f64, padding: &[[f64; 2]]) -> f64 {
    let mut extents = [0_f64; 2];
    for (index, probe) in group.probes.iter().enumerate() {
        for (axis, value) in extents.iter_mut().enumerate() {
            *value = value.max(extent(
                probe,
                axis,
                scale,
                padding.get(index).map_or(0.0, |entry| entry[axis]),
            ));
        }
    }
    extents[0] + extents[1]
}

fn rounding_correction(group: &Group) -> Result<Vec<[f64; 2]>, Error> {
    let Some(verification) = &group.verification else {
        return Ok(Vec::new());
    };
    if !verification.scale.is_finite()
        || verification.scale <= 0.0
        || verification.scale > 1.0
        || verification.extents.len() != group.probes.len()
    {
        return Err(Error::Geometry);
    }
    let mut padding = Vec::with_capacity(group.probes.len());
    for (probe, actual) in group.probes.iter().zip(&verification.extents) {
        valid_nonnegative(actual)?;
        let mut correction = [0.0; 2];
        for axis in 0..2 {
            let residual = actual[axis] - extent(probe, axis, verification.scale, 0.0);
            if residual.abs() > 0.0625 {
                return Err(Error::Baseline);
            }
            // Reserve one CSS layout unit on moving edges, keeping the text floor unchanged.
            correction[axis] = residual.max(0.0) + 1.0 / 64.0;
        }
        padding.push(correction);
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(scale = verification.scale, capacity = group.capacity, actual = ?verification.extents, "Image rounding correction");
    Ok(padding)
}
