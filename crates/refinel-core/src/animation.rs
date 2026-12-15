//! Animation presets, timing, easing, and deterministic preview evaluation.

use crate::ast::{PropValue, ViewNode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationPreset {
    FadeIn,
    SlideUp,
    SlideDown,
    SlideLeft,
    SlideRight,
    Pulse,
    Float,
    Bounce,
    Shake,
}

impl AnimationPreset {
    pub const ALL: [Self; 9] = [
        Self::FadeIn,
        Self::SlideUp,
        Self::SlideDown,
        Self::SlideLeft,
        Self::SlideRight,
        Self::Pulse,
        Self::Float,
        Self::Bounce,
        Self::Shake,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::FadeIn => "fade-in",
            Self::SlideUp => "slide-up",
            Self::SlideDown => "slide-down",
            Self::SlideLeft => "slide-left",
            Self::SlideRight => "slide-right",
            Self::Pulse => "pulse",
            Self::Float => "float",
            Self::Bounce => "bounce",
            Self::Shake => "shake",
        }
    }

    pub fn from_keyword(raw: &str) -> Option<Self> {
        let clean = raw.trim().trim_start_matches(':').to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.keyword() == clean)
    }

    pub fn is_continuous(self) -> bool {
        matches!(
            self,
            Self::Pulse | Self::Float | Self::Bounce | Self::Shake
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationEasing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Spring,
}

impl AnimationEasing {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::EaseIn,
        Self::EaseOut,
        Self::EaseInOut,
        Self::Spring,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::EaseIn => "ease-in",
            Self::EaseOut => "ease-out",
            Self::EaseInOut => "ease-in-out",
            Self::Spring => "spring",
        }
    }

    pub fn from_keyword(raw: &str) -> Option<Self> {
        let clean = raw.trim().trim_start_matches(':').to_ascii_lowercase();
        Self::ALL.into_iter().find(|e| e.keyword() == clean)
    }

    pub fn evaluate(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t * t,
            Self::EaseOut => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Self::Spring => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else {
                    let c = 7.5_f32;
                    1.0 - (-c * t).exp() * ((c * 0.65) * t).cos()
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationLoop {
    Once,
    Infinite,
    Alternate,
}

impl AnimationLoop {
    pub const ALL: [Self; 3] = [Self::Once, Self::Infinite, Self::Alternate];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Infinite => "infinite",
            Self::Alternate => "alternate",
        }
    }

    pub fn from_keyword(raw: &str) -> Option<Self> {
        let clean = raw.trim().trim_start_matches(':').to_ascii_lowercase();
        Self::ALL.into_iter().find(|l| l.keyword() == clean)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationSpec {
    pub preset: AnimationPreset,
    pub duration_ms: f32,
    pub delay_ms: f32,
    pub loop_mode: AnimationLoop,
    pub easing: AnimationEasing,
}

impl AnimationSpec {
    pub fn default_duration_ms(preset: AnimationPreset) -> f32 {
        match preset {
            AnimationPreset::Shake => 420.0,
            AnimationPreset::Pulse | AnimationPreset::Float | AnimationPreset::Bounce => 1400.0,
            _ => 340.0,
        }
    }

    pub fn default_loop(preset: AnimationPreset) -> AnimationLoop {
        if preset.is_continuous() {
            AnimationLoop::Infinite
        } else {
            AnimationLoop::Once
        }
    }

    /// Parses an animation spec from raw keyword/numeric values.
    pub fn from_parts(
        preset_raw: Option<&str>,
        duration_ms: Option<f64>,
        delay_ms: Option<f64>,
        loop_raw: Option<&str>,
        easing_raw: Option<&str>,
    ) -> Option<Self> {
        let preset = AnimationPreset::from_keyword(preset_raw?)?;
        let loop_mode = loop_raw
            .and_then(AnimationLoop::from_keyword)
            .unwrap_or_else(|| Self::default_loop(preset));
        let easing = easing_raw
            .and_then(AnimationEasing::from_keyword)
            .unwrap_or(AnimationEasing::EaseOut);
        let duration_ms = duration_ms
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or_else(|| Self::default_duration_ms(preset));
        let delay_ms = delay_ms
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as f32)
            .unwrap_or(0.0);
        Some(Self {
            preset,
            duration_ms,
            delay_ms,
            loop_mode,
            easing,
        })
    }

    /// Parses an animation spec from an AST view node.
    pub fn from_view_node(node: &ViewNode) -> Option<Self> {
        let kw = |name: &str| -> Option<&str> {
            node.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(crate::ast::LiteralValue::Keyword(k)) => Some(k.as_str()),
                _ => None,
            })
        };
        let num = |name: &str| -> Option<f64> {
            node.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(crate::ast::LiteralValue::Int(i)) => Some(*i as f64),
                PropValue::Literal(crate::ast::LiteralValue::Float(f)) => Some(*f),
                _ => None,
            })
        };
        Self::from_parts(kw("animate"), num("duration"), num("delay"), kw("loop"), kw("easing"))
    }
}

/// Deterministic frame state for Studio preview rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationFrame {
    pub opacity: f32,
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub finished: bool,
}

impl Default for AnimationFrame {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            translate_x: 0.0,
            translate_y: 0.0,
            scale: 1.0,
            rotation_deg: 0.0,
            finished: true,
        }
    }
}

impl AnimationSpec {
    /// Evaluates the visual frame at `elapsed_ms` since the node first appeared.
    pub fn evaluate(&self, elapsed_ms: f32) -> AnimationFrame {
        let duration = self.duration_ms.max(1.0);
        let delayed = elapsed_ms - self.delay_ms;
        if delayed < 0.0 {
            let mut f = self.initial_frame();
            f.finished = false;
            return f;
        }
        let raw = delayed / duration;
        let (cycle_t, finished) = match self.loop_mode {
            AnimationLoop::Once => (raw.clamp(0.0, 1.0), raw >= 1.0),
            AnimationLoop::Infinite => (raw.fract(), false),
            AnimationLoop::Alternate => {
                let m = raw.rem_euclid(2.0);
                let t = if m <= 1.0 { m } else { 2.0 - m };
                (t, false)
            }
        };
        let p = self.easing.evaluate(cycle_t);
        let mut frame = self.frame_at_progress(p, raw);
        frame.finished = finished;
        frame
    }

    fn initial_frame(&self) -> AnimationFrame {
        match self.preset {
            AnimationPreset::FadeIn => AnimationFrame {
                opacity: 0.0,
                ..Default::default()
            },
            AnimationPreset::SlideUp => AnimationFrame {
                translate_y: 18.0,
                opacity: 0.35,
                ..Default::default()
            },
            AnimationPreset::SlideDown => AnimationFrame {
                translate_y: -18.0,
                opacity: 0.35,
                ..Default::default()
            },
            AnimationPreset::SlideLeft => AnimationFrame {
                translate_x: 18.0,
                opacity: 0.35,
                ..Default::default()
            },
            AnimationPreset::SlideRight => AnimationFrame {
                translate_x: -18.0,
                opacity: 0.35,
                ..Default::default()
            },
            _ => AnimationFrame::default(),
        }
    }

    fn frame_at_progress(&self, p: f32, raw: f32) -> AnimationFrame {
        let mut frame = AnimationFrame::default();
        match self.preset {
            AnimationPreset::FadeIn => {
                frame.opacity = p;
            }
            AnimationPreset::SlideUp => {
                frame.opacity = 0.35 + 0.65 * p;
                frame.translate_y = 18.0 * (1.0 - p);
            }
            AnimationPreset::SlideDown => {
                frame.opacity = 0.35 + 0.65 * p;
                frame.translate_y = -18.0 * (1.0 - p);
            }
            AnimationPreset::SlideLeft => {
                frame.opacity = 0.35 + 0.65 * p;
                frame.translate_x = 18.0 * (1.0 - p);
            }
            AnimationPreset::SlideRight => {
                frame.opacity = 0.35 + 0.65 * p;
                frame.translate_x = -18.0 * (1.0 - p);
            }
            AnimationPreset::Pulse => {
                let wave = (p * std::f32::consts::PI).sin();
                frame.opacity = 1.0 - 0.45 * wave;
            }
            AnimationPreset::Float => {
                let wave = (p * std::f32::consts::PI * 2.0).sin();
                frame.translate_y = -6.0 * wave;
            }
            AnimationPreset::Bounce => {
                let wave = (p * std::f32::consts::PI).sin();
                frame.translate_y = -10.0 * wave.abs();
                frame.opacity = 1.0 - 0.12 * wave.abs();
            }
            AnimationPreset::Shake => {
                let wave = (raw * std::f32::consts::PI * 8.0).sin();
                frame.translate_x = 6.0 * wave;
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_parsing_defaults() {
        let spec = AnimationSpec::from_parts(Some("fade-in"), None, None, None, None).unwrap();
        assert_eq!(spec.preset, AnimationPreset::FadeIn);
        assert_eq!(spec.loop_mode, AnimationLoop::Once);
        assert_eq!(spec.easing, AnimationEasing::EaseOut);
        assert!(spec.duration_ms > 0.0);
        let pulse = AnimationSpec::from_parts(Some("pulse"), None, None, None, None).unwrap();
        assert_eq!(pulse.loop_mode, AnimationLoop::Infinite);
        assert!(AnimationSpec::from_parts(Some("none"), None, None, None, None).is_none());
    }

    #[test]
    fn evaluate_entrance_and_loop_frames() {
        let spec = AnimationSpec::from_parts(Some("slide-up"), Some(200.0), Some(0.0), Some("once"), Some("linear")).unwrap();
        let start = spec.evaluate(0.0);
        assert!((start.translate_y - 18.0).abs() < 0.01);
        let end = spec.evaluate(200.0);
        assert!(end.finished);
        assert!(end.translate_y.abs() < 0.01);
        assert!((end.opacity - 1.0).abs() < 0.01);
        let pulse = AnimationSpec::from_parts(Some("pulse"), Some(1000.0), None, None, Some("linear")).unwrap();
        let mid = pulse.evaluate(500.0);
        assert!(!mid.finished);
        assert!(mid.opacity < 0.8);
    }
}
