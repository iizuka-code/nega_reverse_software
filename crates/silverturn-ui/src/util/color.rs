//! Colour-space helpers shared by the UI.
//!
//! The production WB eyedropper samples through the backend from the original
//! source; this module only keeps UI bounds and display helpers.

pub const WB_CONTROL_MIN: f32 = -10.0;
pub const WB_CONTROL_MAX: f32 = 10.0;
pub const WB_SAMPLE_RADIUS: u32 = 3;

pub fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}
