//! Animation presets, custom keyframes, easing curves, and deterministic preview evaluation.

use crate::ast::{LiteralValue, PropValue, ViewNode};
use crate::runtime::ResolvedPropValue;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_KEYFRAMES: usize = 8;
pub const MIN_KEYFRAMES: usize = 2;
pub const MAX_OFFSET_PX: f32 = 500.0;
pub const MAX_SCALE: f32 = 5.0;
pub const DEFAULT_DURATION_MS: f32 = 340.0;
pub const CUSTOM_ANIMATE_KEYWORD: &str = "custom";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationPreset {
    FadeIn,
    ScaleIn,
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
    pub const ALL: [Self; 10] = [
        Self::FadeIn,
        Self::ScaleIn,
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
            Self::ScaleIn => "scale-in",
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
        let clean = normalize_keyword(raw);
        Self::ALL.into_iter().find(|p| p.keyword() == clean)
    }

    pub fn is_continuous(self) -> bool {
        matches!(self, Self::Pulse | Self::Float | Self::Bounce | Self::Shake)
    }
}

fn normalize_keyword(raw: &str) -> String {
    raw.trim().trim_start_matches(':').to_ascii_lowercase()
}

/// A cubic-bezier timing curve with endpoints fixed at (0, 0) and (1, 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezier {
    pub const LINEAR: Self = Self {
        x1: 0.0,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
    };

    pub fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Option<Self> {
        let curve = Self { x1, y1, x2, y2 };
        curve.validate().is_ok().then_some(curve)
    }

    pub fn validate(&self) -> Result<(), String> {
        if ![self.x1, self.y1, self.x2, self.y2]
            .into_iter()
            .all(f32::is_finite)
        {
            return Err("curve values must be finite numbers".to_string());
        }
        if !(0.0..=1.0).contains(&self.x1) || !(0.0..=1.0).contains(&self.x2) {
            return Err("curve X control points must be between 0 and 1".to_string());
        }
        if !(-2.0..=2.0).contains(&self.y1) || !(-2.0..=2.0).contains(&self.y2) {
            return Err("curve Y control points must be between -2 and 2".to_string());
        }
        Ok(())
    }

    /// Parses `"x1 y1 x2 y2"` or `"cubic-bezier(x1, y1, x2, y2)"`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("curve is empty".to_string());
        }
        let mut body = trimmed;
        if let Some(rest) = trimmed
            .strip_prefix("cubic-bezier(")
            .or_else(|| trimmed.strip_prefix("cubic-bezier ("))
            .or_else(|| trimmed.strip_prefix("CubicBezier("))
        {
            body = rest
                .strip_suffix(')')
                .ok_or_else(|| "curve is missing a closing ')'".to_string())?;
        }
        let normalized = body.replace(',', " ");
        let tokens: Vec<&str> = normalized.split_whitespace().collect();
        if tokens.len() != 4 {
            return Err("curve needs four numbers: x1 y1 x2 y2".to_string());
        }
        let mut nums = [0.0_f32; 4];
        for (idx, token) in tokens.iter().enumerate() {
            nums[idx] = token
                .parse::<f32>()
                .map_err(|_| format!("curve value '{token}' is not a number"))?;
        }
        let curve = Self {
            x1: nums[0],
            y1: nums[1],
            x2: nums[2],
            y2: nums[3],
        };
        curve.validate()?;
        Ok(curve)
    }

    /// Canonical, source-friendly encoding: `"0.33 1 0.68 1"`.
    pub fn encode(&self) -> String {
        format!(
            "{} {} {} {}",
            format_decimal(self.x1, 3),
            format_decimal(self.y1, 3),
            format_decimal(self.x2, 3),
            format_decimal(self.y2, 3)
        )
    }

    /// CSS `cubic-bezier(...)` representation.
    pub fn css(&self) -> String {
        format!(
            "cubic-bezier({}, {}, {}, {})",
            format_decimal(self.x1, 3),
            format_decimal(self.y1, 3),
            format_decimal(self.x2, 3),
            format_decimal(self.y2, 3)
        )
    }

    /// Evaluates the curve's output progress for an input progress `t`.
    pub fn evaluate(self, t: f32) -> f32 {
        if !t.is_finite() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let u = self.solve_u(t);
        let inv = 1.0 - u;
        3.0 * inv * inv * u * self.y1 + 3.0 * inv * u * u * self.y2 + u * u * u
    }

    fn sample_x(self, u: f32) -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * self.x1 + 3.0 * inv * u * u * self.x2 + u * u * u
    }

    fn sample_dx(self, u: f32) -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * self.x1
            + 6.0 * inv * u * (self.x2 - self.x1)
            + 3.0 * u * u * (1.0 - self.x2)
    }

    fn solve_u(self, target_x: f32) -> f32 {
        let mut u = target_x;
        for _ in 0..8 {
            let err = self.sample_x(u) - target_x;
            if err.abs() < 1e-5 {
                return u.clamp(0.0, 1.0);
            }
            let dx = self.sample_dx(u);
            if dx.abs() < 1e-6 {
                break;
            }
            u -= err / dx;
            if !u.is_finite() {
                break;
            }
            u = u.clamp(0.0, 1.0);
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if self.sample_x(mid) < target_x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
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
        let clean = normalize_keyword(raw);
        Self::ALL.into_iter().find(|e| e.keyword() == clean)
    }

    /// Uniform eased curve shared by Studio preview and every compiled target.
    pub fn to_bezier(self) -> CubicBezier {
        match self {
            Self::Linear => CubicBezier::LINEAR,
            Self::EaseIn => CubicBezier {
                x1: 0.64,
                y1: 0.0,
                x2: 0.78,
                y2: 0.0,
            },
            Self::EaseOut => CubicBezier {
                x1: 0.33,
                y1: 1.0,
                x2: 0.68,
                y2: 1.0,
            },
            Self::EaseInOut => CubicBezier {
                x1: 0.65,
                y1: 0.0,
                x2: 0.35,
                y2: 1.0,
            },
            Self::Spring => CubicBezier {
                x1: 0.34,
                y1: 1.56,
                x2: 0.64,
                y2: 1.0,
            },
        }
    }

    pub fn evaluate(self, t: f32) -> f32 {
        self.to_bezier().evaluate(t)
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
        let clean = normalize_keyword(raw);
        Self::ALL.into_iter().find(|l| l.keyword() == clean)
    }
}

/// A single keyframe on the normalized timeline.
///
/// `at_percent` is 0..=100, `opacity` is 0..=1, `x`/`y` are pixel offsets,
/// `scale` is 0..=5 (default 1.0), and `rotate` is clockwise degrees (default 0.0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationKeyframe {
    pub at_percent: f32,
    pub opacity: f32,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotate: f32,
}

impl AnimationKeyframe {
    pub fn new(at_percent: f32, opacity: f32, x: f32, y: f32) -> Self {
        Self {
            at_percent,
            opacity,
            x,
            y,
            scale: 1.0,
            rotate: 0.0,
        }
    }

    pub fn with_transform(
        at_percent: f32,
        opacity: f32,
        x: f32,
        y: f32,
        scale: f32,
        rotate: f32,
    ) -> Self {
        Self {
            at_percent,
            opacity,
            x,
            y,
            scale,
            rotate,
        }
    }

    pub fn at(at_percent: f32) -> Self {
        Self {
            at_percent,
            opacity: 1.0,
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotate: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationSpec {
    /// `None` marks a custom keyframe animation.
    pub preset: Option<AnimationPreset>,
    pub duration_ms: f32,
    pub delay_ms: f32,
    pub loop_mode: AnimationLoop,
    pub easing: AnimationEasing,
    /// Custom cubic-bezier overrides the named `easing` curve when set.
    pub curve: Option<CubicBezier>,
    /// Custom keyframes; empty for preset animations.
    pub keyframes: Vec<AnimationKeyframe>,
}

impl AnimationSpec {
    pub fn default_duration_ms(preset: AnimationPreset) -> f32 {
        match preset {
            AnimationPreset::Shake => 420.0,
            AnimationPreset::Pulse | AnimationPreset::Float | AnimationPreset::Bounce => 1400.0,
            _ => DEFAULT_DURATION_MS,
        }
    }

    pub fn default_loop(preset: AnimationPreset) -> AnimationLoop {
        if preset.is_continuous() {
            AnimationLoop::Infinite
        } else {
            AnimationLoop::Once
        }
    }

    /// Keyframes for a built-in preset, used for preview, compilation, and preset-to-custom conversion.
    pub fn preset_keyframes(preset: AnimationPreset) -> Vec<AnimationKeyframe> {
        match preset {
            AnimationPreset::FadeIn => vec![
                AnimationKeyframe::new(0.0, 0.0, 0.0, 0.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::ScaleIn => vec![
                AnimationKeyframe::with_transform(0.0, 0.0, 0.0, 0.0, 0.92, 0.0),
                AnimationKeyframe::with_transform(100.0, 1.0, 0.0, 0.0, 1.0, 0.0),
            ],
            AnimationPreset::SlideUp => vec![
                AnimationKeyframe::new(0.0, 0.0, 0.0, 18.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::SlideDown => vec![
                AnimationKeyframe::new(0.0, 0.0, 0.0, -18.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::SlideLeft => vec![
                AnimationKeyframe::new(0.0, 0.0, 18.0, 0.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::SlideRight => vec![
                AnimationKeyframe::new(0.0, 0.0, -18.0, 0.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::Pulse => vec![
                AnimationKeyframe::new(0.0, 1.0, 0.0, 0.0),
                AnimationKeyframe::new(50.0, 0.55, 0.0, 0.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::Float => vec![
                AnimationKeyframe::new(0.0, 1.0, 0.0, 0.0),
                AnimationKeyframe::new(50.0, 1.0, 0.0, -6.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::Bounce => vec![
                AnimationKeyframe::new(0.0, 1.0, 0.0, 0.0),
                AnimationKeyframe::new(50.0, 0.88, 0.0, -10.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
            AnimationPreset::Shake => vec![
                AnimationKeyframe::new(0.0, 1.0, 0.0, 0.0),
                AnimationKeyframe::new(25.0, 1.0, -6.0, 0.0),
                AnimationKeyframe::new(75.0, 1.0, 6.0, 0.0),
                AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
            ],
        }
    }

    pub fn is_custom(&self) -> bool {
        self.preset.is_none()
    }

    /// Active keyframe timeline: custom keyframes or the preset's built-in keyframes.
    pub fn timeline(&self) -> Vec<AnimationKeyframe> {
        if let Some(preset) = self.preset {
            Self::preset_keyframes(preset)
        } else {
            self.keyframes.clone()
        }
    }

    /// Effective eased curve used between keyframes.
    pub fn easing_curve(&self) -> CubicBezier {
        self.curve.unwrap_or_else(|| self.easing.to_bezier())
    }

    /// CSS `cubic-bezier(...)` timing function for this animation.
    pub fn timing_function(&self) -> String {
        self.easing_curve().css()
    }

    /// Parses an animation spec from raw keyword/numeric values (preset-compatible helper).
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
            preset: Some(preset),
            duration_ms,
            delay_ms,
            loop_mode,
            easing,
            curve: None,
            keyframes: Vec::new(),
        })
    }

    pub(crate) fn from_raw(
        animate_raw: Option<&str>,
        keyframes_raw: Option<&str>,
        duration_ms: Option<f64>,
        delay_ms: Option<f64>,
        loop_raw: Option<&str>,
        easing_raw: Option<&str>,
    ) -> Option<Self> {
        let animate_clean = animate_raw.map(normalize_keyword);
        let preset = match animate_clean.as_deref() {
            Some(CUSTOM_ANIMATE_KEYWORD) => None,
            Some(other) => Some(AnimationPreset::from_keyword(other)?),
            None if keyframes_raw.is_some() => None,
            None => return None,
        };
        let is_custom = preset.is_none();

        let (easing, curve) = match easing_raw {
            Some(raw) if !raw.trim().is_empty() => {
                if let Some(kw) = AnimationEasing::from_keyword(raw) {
                    (kw, None)
                } else if let Ok(curve) = CubicBezier::parse(raw) {
                    (AnimationEasing::EaseOut, Some(curve))
                } else {
                    (AnimationEasing::EaseOut, None)
                }
            }
            _ => (AnimationEasing::EaseOut, None),
        };
        let loop_mode = loop_raw
            .and_then(AnimationLoop::from_keyword)
            .unwrap_or_else(|| match preset {
                Some(p) => Self::default_loop(p),
                None => AnimationLoop::Once,
            });
        let fallback_duration = preset
            .map(Self::default_duration_ms)
            .unwrap_or(DEFAULT_DURATION_MS);
        let duration_ms = duration_ms
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or(fallback_duration);
        let delay_ms = delay_ms
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as f32)
            .unwrap_or(0.0);

        let keyframes = if is_custom {
            parse_keyframes(keyframes_raw?).ok()?
        } else {
            Vec::new()
        };

        Some(Self {
            preset,
            duration_ms,
            delay_ms,
            loop_mode,
            easing,
            curve,
            keyframes,
        })
    }

    /// Parses an animation spec from an AST view node.
    pub fn from_view_node(node: &ViewNode) -> Option<Self> {
        let kw = |name: &str| -> Option<&str> {
            node.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Keyword(k)) => Some(k.as_str()),
                _ => None,
            })
        };
        let text = |name: &str| -> Option<&str> {
            node.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Str(s)) => Some(s.as_str()),
                _ => None,
            })
        };
        let easing_raw = node.prop("easing").and_then(|p| match &p.value {
            PropValue::Literal(LiteralValue::Keyword(k)) => Some(k.as_str()),
            PropValue::Literal(LiteralValue::Str(s)) => Some(s.as_str()),
            _ => None,
        });
        let num = |name: &str| -> Option<f64> {
            node.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Int(i)) => Some(*i as f64),
                PropValue::Literal(LiteralValue::Float(f)) => Some(*f),
                _ => None,
            })
        };
        Self::from_raw(
            kw("animate"),
            text("keyframes"),
            num("duration"),
            num("delay"),
            kw("loop"),
            easing_raw,
        )
    }

    /// Parses an animation spec from resolved live props (used by Studio preview).
    pub fn from_resolved_props(props: &HashMap<String, ResolvedPropValue>) -> Option<Self> {
        let text = |name: &str| -> Option<&str> {
            match props.get(name) {
                Some(ResolvedPropValue::Keyword { value })
                | Some(ResolvedPropValue::String { value }) => Some(value.as_str()),
                _ => None,
            }
        };
        let num = |name: &str| -> Option<f64> {
            match props.get(name) {
                Some(ResolvedPropValue::Number { value }) => Some(*value),
                _ => None,
            }
        };
        Self::from_raw(
            text("animate"),
            text("keyframes"),
            num("duration"),
            num("delay"),
            text("loop"),
            text("easing"),
        )
    }

    /// Evaluates the visual frame at `elapsed_ms` since the node first appeared.
    pub fn evaluate(&self, elapsed_ms: f32) -> AnimationFrame {
        let duration = self.duration_ms.max(1.0);
        let delayed = elapsed_ms - self.delay_ms;
        let keyframes = self.timeline();
        if keyframes.is_empty() {
            return AnimationFrame {
                finished: true,
                ..Default::default()
            };
        }
        if delayed < 0.0 || !delayed.is_finite() {
            let first = keyframes[0];
            let mut frame = AnimationFrame::from_keyframe(first);
            frame.finished = false;
            return frame;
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
        let mut frame = self.frame_at_progress(&keyframes, cycle_t);
        frame.finished = finished;
        frame
    }

    /// Visual frame shown when a triggered animation is idle before its first playback.
    pub fn resting_frame(&self) -> AnimationFrame {
        let keyframes = self.timeline();
        match keyframes.last() {
            Some(last) => AnimationFrame::from_keyframe(*last),
            None => AnimationFrame::default(),
        }
    }

    fn frame_at_progress(&self, keyframes: &[AnimationKeyframe], progress: f32) -> AnimationFrame {
        let percent = progress.clamp(0.0, 1.0) * 100.0;
        let first = keyframes[0];
        let last = keyframes[keyframes.len() - 1];
        if percent <= first.at_percent {
            return AnimationFrame::from_keyframe(first);
        }
        if percent >= last.at_percent {
            return AnimationFrame::from_keyframe(last);
        }
        let mut index = 0usize;
        while index + 1 < keyframes.len() && keyframes[index + 1].at_percent < percent {
            index += 1;
        }
        let a = keyframes[index];
        let b = keyframes[(index + 1).min(keyframes.len() - 1)];
        let span = (b.at_percent - a.at_percent).max(1e-6);
        let local = ((percent - a.at_percent) / span).clamp(0.0, 1.0);
        let eased = self.easing_curve().evaluate(local);
        AnimationFrame {
            opacity: (a.opacity + (b.opacity - a.opacity) * eased).clamp(0.0, 1.0),
            translate_x: a.x + (b.x - a.x) * eased,
            translate_y: a.y + (b.y - a.y) * eased,
            scale: a.scale + (b.scale - a.scale) * eased,
            rotation_deg: a.rotate + (b.rotate - a.rotate) * eased,
            finished: false,
        }
    }
}

/// Deterministic frame state for Studio and runtime preview rendering.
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

impl AnimationFrame {
    fn from_keyframe(kf: AnimationKeyframe) -> Self {
        Self {
            opacity: kf.opacity.clamp(0.0, 1.0),
            translate_x: kf.x,
            translate_y: kf.y,
            scale: kf.scale,
            rotation_deg: kf.rotate,
            finished: false,
        }
    }
}

/// Parses a keyframe timeline string.
///
/// Format: `"0% opacity=0 x=0 y=18; 100% opacity=100 x=0 y=0"`.
/// Channels default to `opacity=100 x=0 y=0`. Opacity is a percentage (0-100),
/// offsets are pixels, and times are percentages on the normalized timeline.
pub fn parse_keyframes(raw: &str) -> Result<Vec<AnimationKeyframe>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("keyframes cannot be empty".to_string());
    }
    let mut out = Vec::new();
    let segments: Vec<&str> = trimmed.split(';').map(str::trim).collect();
    let segment_count = segments
        .iter()
        .rposition(|s| !s.is_empty())
        .map_or(0, |i| i + 1);
    if segment_count == 0 {
        return Err("keyframes cannot be empty".to_string());
    }
    for (idx, segment) in segments[..segment_count].iter().enumerate() {
        if segment.is_empty() {
            return Err(format!("keyframe {} is empty", idx + 1));
        }
        let normalized_segment = segment.replace(',', " ");
        let tokens: Vec<&str> = normalized_segment.split_whitespace().collect();
        let Some(time_token) = tokens.first() else {
            return Err(format!("keyframe {} is empty", idx + 1));
        };
        let time_raw = time_token
            .trim_end_matches('%')
            .trim_end_matches("ms")
            .trim();
        let at_percent: f32 = time_raw
            .parse()
            .map_err(|_| format!("keyframe {}: '{}' is not a time", idx + 1, time_token))?;
        if !at_percent.is_finite() || !(0.0..=100.0).contains(&at_percent) {
            return Err(format!(
                "keyframe {}: time must be between 0% and 100%",
                idx + 1
            ));
        }
        let mut opacity = 1.0_f32;
        let mut x = 0.0_f32;
        let mut y = 0.0_f32;
        let mut scale = 1.0_f32;
        let mut rotate = 0.0_f32;
        let mut seen = [false; 5];
        let mut pos = 1usize;
        while pos < tokens.len() {
            let token = tokens[pos];
            let (key, value_token) =
                if let Some((k, v)) = token.split_once('=').or_else(|| token.split_once(':')) {
                    (k.to_string(), v.to_string())
                } else {
                    let Some(value) = tokens.get(pos + 1) else {
                        return Err(format!(
                            "keyframe {}: '{}' is missing a value",
                            idx + 1,
                            token
                        ));
                    };
                    pos += 1;
                    (token.to_string(), value.to_string())
                };
            let key_lower = key.to_ascii_lowercase();
            let value_raw = value_token
                .trim()
                .trim_end_matches('%')
                .trim_end_matches("px")
                .trim_end_matches("deg")
                .trim();
            let value: f32 = value_raw.parse().map_err(|_| {
                format!(
                    "keyframe {}: '{}' is not a number for '{}'",
                    idx + 1,
                    value_token,
                    key
                )
            })?;
            if !value.is_finite() {
                return Err(format!(
                    "keyframe {}: '{}' must be a finite number",
                    idx + 1,
                    key
                ));
            }
            match key_lower.as_str() {
                "opacity" => {
                    if seen[0] {
                        return Err(format!("keyframe {}: duplicate opacity", idx + 1));
                    }
                    seen[0] = true;
                    opacity = (value / 100.0).clamp(0.0, 1.0);
                    if !(0.0..=100.0).contains(&value) {
                        return Err(format!(
                            "keyframe {}: opacity must be between 0 and 100",
                            idx + 1
                        ));
                    }
                }
                "x" => {
                    if seen[1] {
                        return Err(format!("keyframe {}: duplicate x", idx + 1));
                    }
                    seen[1] = true;
                    if !(-MAX_OFFSET_PX..=MAX_OFFSET_PX).contains(&value) {
                        return Err(format!(
                            "keyframe {}: x must be between -{} and {}",
                            idx + 1,
                            MAX_OFFSET_PX,
                            MAX_OFFSET_PX
                        ));
                    }
                    x = value;
                }
                "y" => {
                    if seen[2] {
                        return Err(format!("keyframe {}: duplicate y", idx + 1));
                    }
                    seen[2] = true;
                    if !(-MAX_OFFSET_PX..=MAX_OFFSET_PX).contains(&value) {
                        return Err(format!(
                            "keyframe {}: y must be between -{} and {}",
                            idx + 1,
                            MAX_OFFSET_PX,
                            MAX_OFFSET_PX
                        ));
                    }
                    y = value;
                }
                "scale" => {
                    if seen[3] {
                        return Err(format!("keyframe {}: duplicate scale", idx + 1));
                    }
                    seen[3] = true;
                    if !(0.0..=MAX_SCALE).contains(&value) {
                        return Err(format!(
                            "keyframe {}: scale must be between 0 and {}",
                            idx + 1,
                            MAX_SCALE
                        ));
                    }
                    scale = value;
                }
                "rotate" => {
                    if seen[4] {
                        return Err(format!("keyframe {}: duplicate rotate", idx + 1));
                    }
                    seen[4] = true;
                    rotate = value;
                }
                other => {
                    return Err(format!(
                        "keyframe {}: unknown channel '{}' (use opacity, x, y, scale, or rotate)",
                        idx + 1,
                        other
                    ));
                }
            }
            pos += 1;
        }
        out.push(AnimationKeyframe {
            at_percent,
            opacity,
            x,
            y,
            scale,
            rotate,
        });
    }
    validate_keyframes(&out)?;
    Ok(out)
}

fn validate_keyframes(keyframes: &[AnimationKeyframe]) -> Result<(), String> {
    if keyframes.len() < MIN_KEYFRAMES {
        return Err(format!("at least {MIN_KEYFRAMES} keyframes are required"));
    }
    if keyframes.len() > MAX_KEYFRAMES {
        return Err(format!("at most {MAX_KEYFRAMES} keyframes are supported"));
    }
    if (keyframes[0].at_percent - 0.0).abs() > 1e-3 {
        return Err("the first keyframe must be at 0%".to_string());
    }
    if (keyframes[keyframes.len() - 1].at_percent - 100.0).abs() > 1e-3 {
        return Err("the last keyframe must be at 100%".to_string());
    }
    for pair in keyframes.windows(2) {
        if pair[1].at_percent <= pair[0].at_percent + 1e-3 {
            return Err("keyframe times must be strictly increasing".to_string());
        }
    }
    for kf in keyframes {
        if !kf.at_percent.is_finite()
            || !kf.opacity.is_finite()
            || !kf.x.is_finite()
            || !kf.y.is_finite()
            || !kf.scale.is_finite()
            || !kf.rotate.is_finite()
        {
            return Err("keyframe values must be finite numbers".to_string());
        }
        if !(0.0..=1.0).contains(&kf.opacity) {
            return Err("keyframe opacity must be between 0 and 100".to_string());
        }
        if !(-MAX_OFFSET_PX..=MAX_OFFSET_PX).contains(&kf.x)
            || !(-MAX_OFFSET_PX..=MAX_OFFSET_PX).contains(&kf.y)
        {
            return Err(format!(
                "keyframe offsets must be between -{MAX_OFFSET_PX} and {MAX_OFFSET_PX}"
            ));
        }
        if !(0.0..=MAX_SCALE).contains(&kf.scale) {
            return Err(format!("keyframe scale must be between 0 and {MAX_SCALE}"));
        }
    }
    Ok(())
}

/// Canonical timeline encoding for `:keyframes`.
pub fn format_keyframes(keyframes: &[AnimationKeyframe]) -> String {
    keyframes
        .iter()
        .map(|kf| {
            let mut s = format!(
                "{}% opacity={} x={} y={}",
                format_decimal(kf.at_percent, 2),
                format_decimal(kf.opacity * 100.0, 1),
                format_decimal(kf.x, 2),
                format_decimal(kf.y, 2)
            );
            if (kf.scale - 1.0).abs() > 1e-4 {
                s.push_str(&format!(" scale={}", format_decimal(kf.scale, 3)));
            }
            if kf.rotate.abs() > 1e-4 {
                s.push_str(&format!(" rotate={}", format_decimal(kf.rotate, 2)));
            }
            s
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Formats a float with at most `decimals` digits and trims trailing zeroes.
pub fn format_decimal(value: f32, decimals: usize) -> String {
    let mut rounded = format!("{:.*}", decimals, value);
    if rounded.contains('.') {
        while rounded.ends_with('0') {
            rounded.pop();
        }
        if rounded.ends_with('.') {
            rounded.pop();
        }
    }
    if rounded.is_empty() || rounded == "-0" {
        "0".to_string()
    } else {
        rounded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_parsing_defaults() {
        let spec = AnimationSpec::from_parts(Some("fade-in"), None, None, None, None).unwrap();
        assert_eq!(spec.preset, Some(AnimationPreset::FadeIn));
        assert_eq!(spec.loop_mode, AnimationLoop::Once);
        assert_eq!(spec.easing, AnimationEasing::EaseOut);
        assert!(spec.duration_ms > 0.0);
        let pulse = AnimationSpec::from_parts(Some("pulse"), None, None, None, None).unwrap();
        assert_eq!(pulse.loop_mode, AnimationLoop::Infinite);
        assert!(AnimationSpec::from_parts(Some("none"), None, None, None, None).is_none());
    }

    #[test]
    fn evaluate_entrance_and_loop_frames() {
        let spec = AnimationSpec::from_parts(
            Some("slide-up"),
            Some(200.0),
            Some(0.0),
            Some("once"),
            Some("linear"),
        )
        .unwrap();
        let start = spec.evaluate(0.0);
        assert!((start.translate_y - 18.0).abs() < 0.01);
        assert!(start.opacity.abs() < 0.01);
        let end = spec.evaluate(200.0);
        assert!(end.finished);
        assert!(end.translate_y.abs() < 0.01);
        assert!((end.opacity - 1.0).abs() < 0.01);
        let pulse =
            AnimationSpec::from_parts(Some("pulse"), Some(1000.0), None, None, Some("linear"))
                .unwrap();
        let mid = pulse.evaluate(500.0);
        assert!(!mid.finished);
        assert!(mid.opacity < 0.8);
    }

    #[test]
    fn curves_parse_solve_and_overshoot() {
        let linear = CubicBezier::parse("0 0 1 1").unwrap();
        assert!((linear.evaluate(0.25) - 0.25).abs() < 0.01);
        let out = CubicBezier::parse("0.33 1 0.68 1").unwrap();
        assert!(out.evaluate(0.5) > 0.5);
        assert!((out.evaluate(0.0) - 0.0).abs() < 1e-5);
        assert!((out.evaluate(1.0) - 1.0).abs() < 1e-5);
        let spring = CubicBezier::parse("cubic-bezier(0.34, 1.56, 0.64, 1)").unwrap();
        let peak = (0..=100)
            .map(|i| spring.evaluate(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.02);
        assert!(CubicBezier::parse("1.2 0 0 1").is_err());
        assert!(CubicBezier::parse("0.2 0 0.4").is_err());
        assert_eq!(out.encode(), "0.33 1 0.68 1");
        assert_eq!(out.css(), "cubic-bezier(0.33, 1, 0.68, 1)");
    }

    #[test]
    fn keyframes_parse_format_roundtrip_and_validate() {
        let kfs = parse_keyframes("0% opacity=0 y=18; 100% opacity=100 y=0").unwrap();
        assert_eq!(kfs.len(), 2);
        assert!((kfs[0].opacity - 0.0).abs() < 1e-5);
        assert!((kfs[0].y - 18.0).abs() < 1e-5);
        let encoded = format_keyframes(&kfs);
        assert_eq!(encoded, "0% opacity=0 x=0 y=18; 100% opacity=100 x=0 y=0");
        let reparsed = parse_keyframes(&encoded).unwrap();
        assert_eq!(kfs, reparsed);
        assert!(parse_keyframes("50% opacity=0; 100% opacity=100").is_err());
        assert!(parse_keyframes("0% opacity=0; 100% opacity=100; 50% opacity=100").is_err());
        assert!(parse_keyframes("0% opacity=0; 100% opacity=120").is_err());
        assert!(parse_keyframes("0% skew=10; 100%").is_err());
        assert!(parse_keyframes("0% scale=-0.1; 100% scale=1").is_err());
        assert!(parse_keyframes("0% scale=5.5; 100% scale=1").is_err());

        let sr = parse_keyframes(
            "0% opacity=0 scale=0.8 rotate=-15; 100% opacity=100 scale=1.2 rotate=30",
        )
        .unwrap();
        assert!((sr[0].scale - 0.8).abs() < 1e-5);
        assert!((sr[0].rotate + 15.0).abs() < 1e-5);
        assert!((sr[1].scale - 1.2).abs() < 1e-5);
        assert!((sr[1].rotate - 30.0).abs() < 1e-5);
        let sr_encoded = format_keyframes(&sr);
        assert_eq!(parse_keyframes(&sr_encoded).unwrap(), sr);
    }

    #[test]
    fn scale_in_preset_and_transform_interpolation() {
        let spec = AnimationSpec::from_parts(
            Some("scale-in"),
            Some(200.0),
            Some(0.0),
            Some("once"),
            Some("linear"),
        )
        .unwrap();
        assert_eq!(spec.preset, Some(AnimationPreset::ScaleIn));
        let start = spec.evaluate(0.0);
        assert!(start.opacity.abs() < 1e-4);
        assert!((start.scale - 0.92).abs() < 1e-4);
        let mid = spec.evaluate(100.0);
        assert!((mid.opacity - 0.5).abs() < 1e-3);
        assert!((mid.scale - 0.96).abs() < 1e-3);
        let end = spec.evaluate(200.0);
        assert!(end.finished);
        assert!((end.opacity - 1.0).abs() < 1e-4);
        assert!((end.scale - 1.0).abs() < 1e-4);

        let rot = AnimationSpec::from_raw(
            Some("custom"),
            Some("0% scale=0.5 rotate=0; 100% scale=1.5 rotate=180"),
            Some(1000.0),
            Some(0.0),
            Some("once"),
            Some("linear"),
        )
        .unwrap();
        let rot_mid = rot.evaluate(500.0);
        assert!((rot_mid.scale - 1.0).abs() < 1e-3);
        assert!((rot_mid.rotation_deg - 90.0).abs() < 1e-2);
    }

    #[test]
    fn custom_spec_evaluates_multiple_keyframes_with_easing() {
        let spec = AnimationSpec::from_raw(
            Some("custom"),
            Some("0% opacity=0 y=18; 50% opacity=100 y=-6; 100% opacity=50 y=0"),
            Some(1000.0),
            Some(0.0),
            Some("once"),
            Some("linear"),
        )
        .unwrap();
        assert!(spec.is_custom());
        let start = spec.evaluate(0.0);
        assert!((start.translate_y - 18.0).abs() < 0.01);
        let mid = spec.evaluate(500.0);
        assert!((mid.opacity - 1.0).abs() < 0.01);
        assert!((mid.translate_y + 6.0).abs() < 0.01);
        let end = spec.evaluate(1000.0);
        assert!(end.finished);
        assert!((end.opacity - 0.5).abs() < 0.01);
        assert!((end.translate_y - 0.0).abs() < 0.01);
    }

    #[test]
    fn custom_curve_overrides_named_easing() {
        let spec = AnimationSpec::from_raw(
            Some("custom"),
            Some("0% opacity=0; 100% opacity=100"),
            Some(1000.0),
            None,
            Some("once"),
            Some("0.64 0 0.78 0"),
        )
        .unwrap();
        assert!(spec.curve.is_some());
        let early = spec.evaluate(250.0);
        assert!(early.opacity < 0.1);
        assert!(spec.timing_function().starts_with("cubic-bezier("));
    }
}
