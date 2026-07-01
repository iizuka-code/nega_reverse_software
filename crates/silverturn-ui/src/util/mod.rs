//! Shared helpers.
//!
//! - [`preview_math`] — preview zoom / pan maths.
//! - [`files`]        — path scanning, output filename construction, supported extensions.
//! - [`color`]        — WB sampling, WB delta solver, linear ↔ sRGB.
//! - [`image`]        — `ImageBuffer` → `ColorImage` conversion, proxy downsample.
//! - [`persist`]      — `UiState` TOML-like serialisation.

pub mod color;
pub mod files;
pub mod image;
pub mod persist;
pub mod preview_math;
