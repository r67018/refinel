//! Shared element shadow constants and helpers.

/// Maximum accepted `:shadow` value. `:shadow` is expressed as a percentage from 0 to 100,
/// where 0 means no shadow and 100 means a fully opaque black shadow.
pub const SHADOW_MAX_STRENGTH: f64 = 100.0;
/// Default blur radius in logical pixels for element shadows.
pub const SHADOW_BLUR_RADIUS: f64 = 12.0;
/// Default vertical offset in logical pixels for element shadows.
pub const SHADOW_OFFSET_Y: f64 = 4.0;

/// Clamps a raw `:shadow` strength into the supported 0..=100 range.
pub fn shadow_strength(raw: f64) -> f64 {
    if raw.is_finite() {
        raw.clamp(0.0, SHADOW_MAX_STRENGTH)
    } else {
        0.0
    }
}

/// Converts a `:shadow` strength percentage into a 0.0..=1.0 black alpha value.
pub fn shadow_alpha(raw: f64) -> f64 {
    shadow_strength(raw) / SHADOW_MAX_STRENGTH
}
