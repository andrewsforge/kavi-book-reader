//! Face descriptors, including variable axes and contradictory legacy metadata.

#[derive(Clone, Debug)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
pub(super) struct Axis {
    pub tag: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
pub(super) struct Metadata {
    pub family: String,
    pub subfamily: String,
    pub postscript: String,
    pub weight: u16,
    pub effective_weight: u16,
    pub width: f32,
    pub italic: bool,
    pub oblique: bool,
    pub axes: Vec<Axis>,
}

fn name(face: &ttf_parser::Face<'_>, id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|name| name.name_id == id)
        .filter_map(|name| {
            name.to_string()
                .map(|text| (name.language_id != 0x0409, text))
        })
        .min_by_key(|(non_english, _)| *non_english)
        .map(|(_, text)| text)
}

pub(super) fn read(bytes: &[u8], index: u32) -> Option<Metadata> {
    let face = ttf_parser::Face::parse(bytes, index).ok()?;
    let family = name(&face, 16).or_else(|| name(&face, 1))?;
    if family.is_empty() || family.starts_with('.') {
        return None;
    }
    let subfamily = name(&face, 17)
        .or_else(|| name(&face, 2))
        .unwrap_or_default();
    let weight = face.weight().to_number();
    let axes: Vec<Axis> = face
        .variation_axes()
        .into_iter()
        .filter(|axis| {
            axis.min_value.is_finite()
                && axis.def_value.is_finite()
                && axis.max_value.is_finite()
                && axis.min_value <= axis.def_value
                && axis.def_value <= axis.max_value
        })
        .map(|axis| Axis {
            tag: axis.tag.to_string(),
            min: axis.min_value,
            default: axis.def_value,
            max: axis.max_value,
        })
        .collect();
    // CSS ital has only the upright and italic endpoints. Do not offer a face
    // for which neither endpoint can be registered: it would silently fall back.
    if axes.iter().any(|axis| {
        axis.tag == "ital"
            && !(axis.min <= 0.0 && axis.max >= 0.0 || axis.min <= 1.0 && axis.max >= 1.0)
    }) {
        return None;
    }
    // Reconcile a numeric weight only when both the name and selection flags
    // explicitly agree on regular. Do not relabel a genuinely bold-only face.
    let declared_regular = matches!(
        subfamily.to_ascii_lowercase().as_str(),
        "regular" | "normal" | "roman" | "book"
    );
    let effective_weight = if axes.is_empty()
        && declared_regular
        && face.is_regular()
        && !face.is_bold()
        && !face.is_italic()
        && !face.is_oblique()
    {
        400
    } else if axes.is_empty()
        && weight == 400
        && face.is_bold()
        && matches!(
            subfamily.to_ascii_lowercase().as_str(),
            "bold" | "bold italic" | "bold oblique"
        )
    {
        // The inverse conflict must not make a bold-only file look regular.
        700
    } else {
        weight
    };
    let width = match face.width().to_number() {
        1 => 50.0,
        2 => 62.5,
        3 => 75.0,
        4 => 87.5,
        6 => 112.5,
        7 => 125.0,
        8 => 150.0,
        9 => 200.0,
        _ => 100.0,
    };
    Some(Metadata {
        family,
        subfamily,
        postscript: name(&face, 6).unwrap_or_default(),
        weight,
        effective_weight,
        width,
        italic: face.is_italic(),
        oblique: face.is_oblique(),
        axes,
    })
}

impl Metadata {
    pub(super) fn identity(&self) -> String {
        let mut axes = String::new();
        for axis in &self.axes {
            axes.push_str(&axis.tag);
            for value in [axis.min, axis.default, axis.max] {
                axes.push(':');
                axes.push_str(&value.to_string());
            }
            axes.push(';');
        }
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.subfamily,
            self.postscript,
            self.weight,
            self.effective_weight,
            self.width,
            self.italic,
            self.oblique,
            axes
        )
    }
    pub(super) fn axis(&self, tag: &str) -> Option<&Axis> {
        self.axes.iter().find(|axis| axis.tag == tag)
    }

    pub(super) fn regular(&self) -> bool {
        let upright = self
            .axis("ital")
            .map_or(!self.italic, |axis| axis.min <= 0.0 && axis.max >= 0.0)
            && self
                .axis("slnt")
                .map_or(!self.oblique, |axis| axis.min <= 0.0 && axis.max >= 0.0);
        let weight = self
            .axis("wght")
            .map_or(self.effective_weight == 400, |axis| {
                axis.min <= 400.0 && axis.max >= 400.0
            });
        // A condensed family can have a genuine regular face at its natural width.
        upright && weight
    }
}
