//! Bounded numerical inputs for rechecking a completed layout before admission.

use ebook_engine::metrics::units::{UnitContext, UnitExtent, UnitInput};
use ebook_engine::source::{Address, Scope};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub const MAX_UNITS: usize = 16_384;
pub const MAX_STRUTS: usize = 64;
pub const MAX_HOSTS: usize = 16;
pub const MAX_IMAGES: usize = 64;

/// Separate namespace for a result that needs live verification. The ordinary
/// key already binds the source bytes, prepared roles, renderer and typography.
pub fn key(native: &str, environment: &str, faces: &str) -> String {
    let mut digest = Sha256::new();
    for value in [native, environment, faces] {
        field(&mut digest, value.as_bytes());
    }
    format!("residual|v1|{:x}", digest.finalize())
}

/// One body block or a whole note, using ordinals in the owning source.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockRef(pub Option<u32>, pub u32);

impl BlockRef {
    pub const fn new(scope: Scope, block: u32) -> Self {
        Self(
            match scope {
                Scope::Body => None,
                Scope::Note(note) => Some(note),
            },
            block,
        )
    }

    pub fn scope(self) -> Scope {
        self.0.map_or(Scope::Body, Scope::Note)
    }

    const fn valid(self) -> bool {
        self.0.is_none() || self.1 == 0
    }
}

/// A representative complete unit by block, atom and UTF-8 byte boundary.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnitRef(pub BlockRef, pub u32, pub usize);

impl From<Address> for UnitRef {
    fn from(address: Address) -> Self {
        Self(
            BlockRef::new(address.scope, address.block),
            address.atom,
            address.byte,
        )
    }
}

/// Exact `f32` bits, never a tolerance-based comparison of glyph geometry.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent(pub [u32; 3]);

impl From<UnitExtent> for Extent {
    fn from(value: UnitExtent) -> Self {
        Self([value.advance, value.ascent, value.descent].map(f32::to_bits))
    }
}

impl Extent {
    fn valid(self) -> bool {
        self.0.into_iter().all(valid_bits)
    }
}

fn valid_bits(bits: u32) -> bool {
    let value = f32::from_bits(bits);
    value.is_finite() && value >= 0.0
}

/// Unit origin, canonical emitted input digest and accepted extent.
#[derive(Serialize, Deserialize)]
pub struct Unit(pub UnitRef, pub [u8; 32], pub Extent);

/// Paragraph element in a body/note context, its input digest and accepted strut.
#[derive(Serialize, Deserialize)]
pub struct Strut(pub BlockRef, pub usize, pub [u8; 32], pub Extent);

/// Complete residual set, in source order. The accompanying result keeps the
/// accepted image extents and footer; `fits` adds their actual fitted boxes.
#[derive(Default, Serialize, Deserialize)]
pub struct Witness {
    pub units: Vec<Unit>,
    pub struts: Vec<Strut>,
    pub hosts: Vec<BlockRef>,
    pub fits: Vec<(usize, [u32; 2])>,
}

impl Witness {
    pub fn valid(&self, measured: &super::super::Measured) -> bool {
        self.units.len() <= MAX_UNITS
            && self.units.len() < measured.units
            && self.struts.len() <= MAX_STRUTS
            && self.hosts.len() <= MAX_HOSTS
            && self.fits.len() <= MAX_IMAGES
            && measured.images.len() <= MAX_IMAGES
            && measured.tables.is_empty()
            && self.hosts.is_empty() == measured.images.is_empty()
            && self.units.windows(2).all(|pair| pair[0].0 < pair[1].0)
            && self.struts.windows(2).all(|pair| pair[0].1 < pair[1].1)
            && self.hosts.windows(2).all(|pair| pair[0] < pair[1])
            && self.fits.windows(2).all(|pair| pair[0].0 < pair[1].0)
            && self
                .units
                .iter()
                .all(|unit| unit.0 .0.valid() && unit.2.valid())
            && self
                .struts
                .iter()
                .all(|strut| strut.0.valid() && strut.3.valid())
            && self.hosts.iter().all(|host| host.valid())
            && self
                .fits
                .iter()
                .all(|(_, bits)| bits.iter().copied().all(valid_bits))
    }
}

fn field(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn context(hash: &mut Sha256, value: &UnitContext) {
    hash.update([u8::from(value.note)]);
    hash.update((value.ancestors.len() as u64).to_le_bytes());
    for shell in &value.ancestors {
        field(hash, shell.as_bytes());
    }
    field(hash, value.closing.as_bytes());
}

/// Match the exact representation of a text unit without storing its content.
pub fn unit_digest(input: &UnitInput) -> [u8; 32] {
    let mut hash = Sha256::new();
    context(&mut hash, &input.context);
    field(&mut hash, input.html.as_bytes());
    hash.finalize().into()
}

/// Match the exact paragraph shell supplied to the strut measurer.
pub fn strut_digest(input: &UnitContext) -> [u8; 32] {
    let mut hash = Sha256::new();
    context(&mut hash, input);
    hash.finalize().into()
}
