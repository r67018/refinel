use crate::icons::{self, Icon};
use crate::motion::{MotionStore, SpringSpec};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response, Sense,
    Shadow, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSchemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ColorSchemePreference {
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::System => Icon::AutoTheme,
            Self::Light => Icon::Sun,
            Self::Dark => Icon::Moon,
        }
    }

    pub fn help_label(self) -> &'static str {
        match self {
            Self::System => "外観 自動",
            Self::Light => "外観 ライト",
            Self::Dark => "外観 ダーク",
        }
    }

    pub fn is_dark(self, os_dark: bool) -> bool {
        match self {
            Self::System => os_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Faithful macOS SwiftUI light/dark color palette and surface tokens.
/// Uses calibrated opaque/high-opacity sRGB colors (avoiding washed-out translucent gray overlays)
/// and strictly borderless surfaces (`Stroke::NONE` on all UI chrome and widgets).
#[derive(Debug, Clone, Copy)]
pub struct ResolvedTheme {
    pub is_dark: bool,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub canvas_bg: Color32,
    pub comparison_bg: Color32,
    pub hud_surface: Color32,
    pub popover_surface: Color32,
    pub side_panel_surface: Color32,
    pub card_surface: Color32,
    pub card_surface_solid: Color32,
    pub recessed_fill: Color32,
    pub control_fill: Color32,
    pub control_hover: Color32,
    pub control_disabled: Color32,
    pub badge_fill: Color32,
    pub segment_thumb: Color32,
    pub slider_track: Color32,
    pub grabber_fill: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_badge: Color32,
    pub text_tertiary: Color32,
    pub status_green: Color32,
    pub status_orange: Color32,
    pub status_red: Color32,
    pub selection_wash: Color32,
    pub hover_wash: Color32,
    pub knob_fill: Color32,
}

impl ResolvedTheme {
    pub fn for_dark(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                accent: Color32::from_rgb(10, 132, 255), // #0A84FF
                accent_hover: Color32::from_rgb(42, 150, 255),
                on_accent: Color32::WHITE,
                canvas_bg: Color32::from_rgb(15, 23, 42),
                comparison_bg: Color32::from_rgb(18, 20, 26),
                hud_surface: Color32::from_rgba_unmultiplied(26, 28, 34, 246),
                popover_surface: Color32::from_rgba_unmultiplied(26, 28, 34, 246),
                side_panel_surface: Color32::from_rgb(26, 28, 34),
                card_surface: Color32::from_rgb(37, 40, 48),
                card_surface_solid: Color32::from_rgb(37, 40, 48),
                recessed_fill: Color32::from_rgb(28, 30, 37),
                control_fill: Color32::from_rgb(47, 51, 61),
                control_hover: Color32::from_rgb(58, 63, 75),
                control_disabled: Color32::from_rgb(34, 37, 45),
                badge_fill: Color32::from_rgb(48, 52, 62),
                segment_thumb: Color32::from_rgb(66, 71, 84),
                slider_track: Color32::from_rgb(58, 63, 75),
                grabber_fill: Color32::from_rgb(78, 84, 98),
                text_primary: Color32::from_rgb(242, 244, 248), // #F2F4F8
                text_secondary: Color32::from_rgb(156, 163, 178), // #9CA3B2
                text_badge: Color32::from_rgb(209, 214, 224), // #D1D6E0
                text_tertiary: Color32::from_rgb(104, 112, 128), // #687080
                status_green: Color32::from_rgb(48, 209, 88),
                status_orange: Color32::from_rgb(255, 159, 10),
                status_red: Color32::from_rgb(255, 69, 58),
                selection_wash: Color32::from_rgba_unmultiplied(10, 132, 255, 22),
                hover_wash: Color32::from_rgba_unmultiplied(186, 202, 228, 16),
                knob_fill: Color32::WHITE,
            }
        } else {
            Self {
                is_dark: false,
                accent: Color32::from_rgb(0, 122, 255), // #007AFF
                accent_hover: Color32::from_rgb(0, 108, 232),
                on_accent: Color32::WHITE,
                canvas_bg: Color32::from_rgb(248, 250, 252),
                comparison_bg: Color32::from_rgb(236, 239, 244),
                hud_surface: Color32::from_rgba_unmultiplied(248, 249, 251, 248),
                popover_surface: Color32::from_rgba_unmultiplied(248, 249, 251, 248),
                side_panel_surface: Color32::from_rgb(248, 249, 251),
                card_surface: Color32::from_rgb(255, 255, 255),
                card_surface_solid: Color32::from_rgb(255, 255, 255),
                recessed_fill: Color32::from_rgb(235, 238, 243),
                control_fill: Color32::from_rgb(238, 241, 246),
                control_hover: Color32::from_rgb(226, 231, 238),
                control_disabled: Color32::from_rgb(242, 244, 248),
                badge_fill: Color32::from_rgb(236, 239, 244),
                segment_thumb: Color32::WHITE,
                slider_track: Color32::from_rgb(218, 223, 232),
                grabber_fill: Color32::from_rgb(196, 202, 214),
                text_primary: Color32::from_rgb(17, 24, 39), // #111827
                text_secondary: Color32::from_rgb(107, 114, 128), // #6B7280
                text_badge: Color32::from_rgb(55, 65, 81), // #374151
                text_tertiary: Color32::from_rgb(156, 163, 175), // #9CA3AF
                status_green: Color32::from_rgb(52, 199, 89),
                status_orange: Color32::from_rgb(255, 149, 0),
                status_red: Color32::from_rgb(255, 59, 48),
                selection_wash: Color32::from_rgba_unmultiplied(0, 122, 255, 16),
                hover_wash: Color32::from_rgba_unmultiplied(17, 24, 39, 10),
                knob_fill: Color32::WHITE,
            }
        }
    }

    pub fn hud_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 112 } else { 28 }),
        }
    }

    pub fn popover_ambient_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 128 } else { 36 }),
        }
    }

    pub fn popover_contact_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 78 } else { 20 }),
        }
    }

    pub fn side_panel_shadow(&self) -> Shadow {
        Shadow {
            offset: [-4, 0],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 96 } else { 24 }),
        }
    }

    pub fn card_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 46 } else { 14 }),
        }
    }

    pub fn segment_thumb_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 64 } else { 26 }),
        }
    }

    pub fn knob_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 1],
            blur: 5,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 96 } else { 42 }),
        }
    }

    pub fn pill_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 72 } else { 26 }),
        }
    }
}

/// Applies strict borderless SwiftUI-faithful `egui::Visuals` & overlay scrollbars globally
/// (`Stroke::NONE` everywhere; TextEdit never draws egui's default muddy gray fill or focus stroke).
pub fn apply_egui_visuals(ctx: &egui::Context, theme: &ResolvedTheme) {
    let mut visuals = if theme.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = theme.canvas_bg;
    visuals.window_fill = theme.popover_surface;
    visuals.window_stroke = Stroke::NONE;
    visuals.window_shadow = theme.popover_ambient_shadow();
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.popup_shadow = theme.popover_ambient_shadow();
    visuals.override_text_color = Some(theme.text_primary);
    visuals.extreme_bg_color = theme.recessed_fill;
    visuals.faint_bg_color = theme.recessed_fill;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        theme.accent.r(),
        theme.accent.g(),
        theme.accent.b(),
        72,
    );
    visuals.selection.stroke = Stroke::NONE;
    visuals.text_cursor.stroke = Stroke::new(1.5_f32, theme.accent);

    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.bg_stroke = Stroke::NONE;
        w.expansion = 0.0;
        w.corner_radius = CornerRadius::same(8);
    }

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme.text_primary);

    visuals.widgets.inactive.bg_fill = theme.control_fill;
    visuals.widgets.inactive.weak_bg_fill = theme.control_fill;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, theme.text_primary);

    visuals.widgets.hovered.bg_fill = theme.control_hover;
    visuals.widgets.hovered.weak_bg_fill = theme.control_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, theme.text_primary);

    visuals.widgets.active.bg_fill = theme.control_hover;
    visuals.widgets.active.weak_bg_fill = theme.control_hover;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, theme.text_primary);

    visuals.widgets.open.bg_fill = theme.control_hover;
    visuals.widgets.open.weak_bg_fill = theme.control_hover;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, theme.text_primary);

    ctx.set_visuals(visuals);

    // Slim macOS-style floating overlay scrollbars (zero trough chrome, zero card width shift).
    ctx.style_mut(|style| {
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 5.5,
            handle_min_length: 32.0,
            bar_inner_margin: 3.0,
            bar_outer_margin: 3.0,
            floating_width: 4.5,
            floating_allocated_width: 0.0,
            foreground_color: false,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            dormant_handle_opacity: 0.42,
            active_handle_opacity: 0.62,
            interact_handle_opacity: 0.88,
        };
    });
}

// MARK: - Color Helpers

pub fn parse_hex_color(raw: &str) -> Option<Color32> {
    let hex = raw.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color32::from_rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Color32::from_rgba_unmultiplied(r, g, b, a))
        }
        _ => None,
    }
}

pub fn color_to_hex(c: Color32) -> String {
    if c.a() == 255 {
        format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a())
    }
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) + ((y as f32) - (x as f32)) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

pub fn with_alpha_scale(c: Color32, factor: f32) -> Color32 {
    let a = ((c.a() as f32) * factor.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn rgb_to_hsv(c: Color32) -> (f32, f32, f32) {
    let r = c.r() as f32 / 255.0;
    let g = c.g() as f32 / 255.0;
    let b = c.b() as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let h = if delta < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let s = if max < 1e-6 { 0.0 } else { delta / max };
    (h / 360.0, s, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32, a: u8) -> Color32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgba_unmultiplied(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        a,
    )
}

// MARK: - SwiftUI-Faithful Borderless Custom Controls

/// Paints a soft borderless elevated surface (`Stroke::NONE`) with multi-layer ambient shadow.
pub fn paint_elevated_surface(
    painter: &egui::Painter,
    rect: Rect,
    radius: u8,
    fill: Color32,
    shadows: &[Shadow],
) {
    let cr = CornerRadius::same(radius);
    for sh in shadows {
        painter.add(Shape::from(sh.as_shape(rect, cr)));
    }
    painter.rect_filled(rect, cr, fill);
}

/// Visual emphasis for segmented control active thumbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentStyle {
    /// Solid Apple Blue (`#0A84FF` / `#007AFF`) thumb with pure white text (HUD `操作`/`編集`, font presets).
    Accent,
    /// Subtle elevated neutral thumb (`rgb(66,71,84)` dark / `#FFFFFF` light) for secondary tracks (3-way token switch).
    Elevated,
}

/// Classic macOS SwiftUI SegmentedPicker with a spring-sliding pill thumb and ZERO borders.
#[allow(clippy::too_many_arguments)]
pub fn segmented_control(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    anim_key: &str,
    labels: &[&str],
    selected_index: usize,
    height: f32,
    font_size: f32,
    capsule: bool,
    style: SegmentStyle,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let count = labels.len();
    let clamped_selected = selected_index.min(count - 1);
    let desired_w = ui.available_width().max(count as f32 * 44.0);
    let (track_rect, _) = ui.allocate_exact_size(vec2(desired_w, height), Sense::hover());

    let track_radius = if capsule {
        (height * 0.5).round() as u8
    } else {
        9
    };
    ui.painter().rect_filled(
        track_rect,
        CornerRadius::same(track_radius),
        theme.recessed_fill,
    );

    let pad = 2.5;
    let inner_rect = track_rect.shrink(pad);
    let seg_w = inner_rect.width() / count as f32;

    let animated_idx = motion.animate(
        anim_key,
        clamped_selected as f32,
        SpringSpec::swiftui_default(),
    );
    let thumb_x = inner_rect.min.x + animated_idx * seg_w;
    let thumb_rect = Rect::from_min_size(
        pos2(thumb_x, inner_rect.min.y),
        vec2(seg_w, inner_rect.height()),
    );
    let thumb_radius = if capsule {
        (thumb_rect.height() * 0.5).round() as u8
    } else {
        7
    };

    let thumb_fill = match style {
        SegmentStyle::Accent => theme.accent,
        SegmentStyle::Elevated => theme.segment_thumb,
    };

    paint_elevated_surface(
        ui.painter(),
        thumb_rect,
        thumb_radius,
        thumb_fill,
        &[theme.segment_thumb_shadow()],
    );

    let mut clicked = None;
    for (idx, label) in labels.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            pos2(inner_rect.min.x + idx as f32 * seg_w, inner_rect.min.y),
            vec2(seg_w, inner_rect.height()),
        );
        let resp = ui.interact(seg_rect, ui.id().with((anim_key, idx)), Sense::click());
        if resp.clicked() && idx != clamped_selected {
            clicked = Some(idx);
        }
        let is_selected = idx == clamped_selected;
        let text_color = if is_selected {
            match style {
                SegmentStyle::Accent => theme.on_accent,
                SegmentStyle::Elevated => {
                    if theme.is_dark {
                        Color32::WHITE
                    } else {
                        theme.text_primary
                    }
                }
            }
        } else if resp.hovered() {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        let font = FontId::new(font_size, FontFamily::Proportional);
        let galley = ui.fonts(|f| f.layout_no_wrap((*label).to_string(), font, text_color));
        let clipped = ui
            .painter()
            .with_clip_rect(seg_rect.intersect(ui.clip_rect()));
        let text_pos = pos2(
            seg_rect.center().x - galley.size().x * 0.5,
            seg_rect.center().y - galley.size().y * 0.5,
        );
        clipped.galley(text_pos, galley.clone(), text_color);
        if is_selected {
            // Crisp medium-semibold optical reinforcement on active segment.
            clipped.galley(
                text_pos + vec2(0.35, 0.0),
                galley,
                with_alpha_scale(text_color, 0.55),
            );
        }
    }

    clicked
}

/// Compact sliding segmented control sized to fit its labels (used in HUD `操作` / `編集`).
#[allow(clippy::too_many_arguments)]
pub fn compact_segmented_control(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    anim_key: &str,
    labels: &[&str],
    selected_index: usize,
    seg_width: f32,
    height: f32,
) -> Option<usize> {
    let total_w = seg_width * labels.len() as f32 + 5.0;
    ui.allocate_ui(vec2(total_w, height), |ui| {
        segmented_control(
            ui,
            motion,
            theme,
            anim_key,
            labels,
            selected_index,
            height,
            12.0,
            true,
            SegmentStyle::Accent,
        )
    })
    .inner
}

/// SwiftUI-faithful custom slider: crisp filled track + optional discrete tick marks + Apple-blue
/// active fill + elevated white knob whose radius springs smoothly on hover/drag. ZERO border strokes!
/// Returns `(changed, drag_stopped)`.
#[allow(clippy::too_many_arguments)]
pub fn swiftui_slider(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    id_key: &str,
    value: &mut f64,
    min: f64,
    max: f64,
    step: f64,
) -> (bool, bool) {
    let desired_w = ui.available_width().max(80.0);
    let height = 24.0;
    let (rect, response) = ui.allocate_exact_size(vec2(desired_w, height), Sense::click_and_drag());

    let pad_x = 9.0;
    let track_min_x = rect.min.x + pad_x;
    let track_max_x = (rect.max.x - pad_x).max(track_min_x + 1.0);
    let track_w = track_max_x - track_min_x;

    let mut changed = false;
    let span = (max - min).max(1e-6);

    if (response.dragged() || response.clicked())
        && let Some(pointer_pos) = response.interact_pointer_pos()
    {
        let frac = ((pointer_pos.x - track_min_x) / track_w).clamp(0.0, 1.0) as f64;
        let raw = min + frac * span;
        let stepped = if step > 0.0 {
            ((raw - min) / step).round() * step + min
        } else {
            raw
        };
        let clamped = stepped.clamp(min, max);
        if (clamped - *value).abs() > 1e-6 {
            *value = clamped;
            changed = true;
        }
    }

    let frac = ((*value - min) / span).clamp(0.0, 1.0) as f32;
    let cy = rect.center().y;
    let track_h = 4.0;

    // Background track (filled rounded rect, Stroke::NONE)
    let bg_track = Rect::from_min_max(
        pos2(track_min_x, cy - track_h * 0.5),
        pos2(track_max_x, cy + track_h * 0.5),
    );
    ui.painter()
        .rect_filled(bg_track, CornerRadius::same(2), theme.slider_track);

    // Subtle discrete tick marks for low-step sliders (e.g. 6-step Weight selector)
    if step > 0.0 {
        let tick_count = (span / step).round() as usize;
        if (2..=8).contains(&tick_count) {
            for i in 0..=tick_count {
                let t = i as f32 / tick_count as f32;
                let tx = track_min_x + t * track_w;
                let tick_rect = Rect::from_center_size(pos2(tx, cy), vec2(2.0, 9.0));
                ui.painter()
                    .rect_filled(tick_rect, CornerRadius::same(1), theme.slider_track);
            }
        }
    }

    // Active accent fill
    let thumb_x = track_min_x + frac * track_w;
    if frac > 0.005 {
        let active_track = Rect::from_min_max(
            pos2(track_min_x, cy - track_h * 0.5),
            pos2(thumb_x.max(track_min_x + 2.0), cy + track_h * 0.5),
        );
        ui.painter()
            .rect_filled(active_track, CornerRadius::same(2), theme.accent);
    }

    // Elevated white circular thumb with spring radius growth (`7.5 -> 9.0`)
    let active = response.hovered() || response.dragged();
    let knob_radius = motion.animate(
        &format!("slider_knob:{id_key}"),
        if active { 8.8 } else { 7.5 },
        SpringSpec::interactive(),
    );
    let knob_center = pos2(thumb_x, cy);
    let knob_rect = Rect::from_center_size(knob_center, Vec2::splat(knob_radius * 2.0));
    let knob_cr = CornerRadius::same(knob_radius.ceil() as u8);
    ui.painter()
        .add(Shape::from(theme.knob_shadow().as_shape(knob_rect, knob_cr)));
    ui.painter()
        .circle_filled(knob_center, knob_radius, theme.knob_fill);

    let drag_stopped = response.drag_stopped() || (response.clicked() && !response.dragged());
    (changed, drag_stopped)
}

/// Spring-animated circular icon button with hover blend and press scale (`1.0 -> 0.94 -> 1.0`).
#[allow(clippy::too_many_arguments)]
pub fn icon_circle_button(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    key: &str,
    icon: Icon,
    diameter: f32,
    active_accent: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), sense);

    let hover_t = motion.animate(
        &format!("icon_btn_hover:{key}"),
        if enabled && response.hovered() { 1.0 } else { 0.0 },
        SpringSpec::interactive(),
    );
    let scale = motion.animate(
        &format!("icon_btn_scale:{key}"),
        if enabled && response.is_pointer_button_down_on() {
            0.94
        } else {
            1.0
        },
        SpringSpec::interactive(),
    );

    let fill = if !enabled {
        theme.control_disabled
    } else if active_accent {
        lerp_color(theme.accent, theme.accent_hover, hover_t)
    } else {
        lerp_color(theme.control_fill, theme.control_hover, hover_t)
    };

    let fg = if !enabled {
        theme.text_tertiary
    } else if active_accent {
        theme.on_accent
    } else {
        theme.text_primary
    };

    let draw_r = (diameter * 0.5) * scale;
    ui.painter().circle_filled(rect.center(), draw_r, fill);

    let icon_size = (diameter * 0.54) * scale;
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
    icons::paint_icon(ui.painter(), icon_rect, icon, fg);

    if !tooltip.is_empty() {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

/// Borderless SwiftUI-style pill/rounded button with spring hover blend and press scale.
#[allow(clippy::too_many_arguments)]
pub fn pill_button(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    key: &str,
    label: &str,
    icon: Option<Icon>,
    primary: bool,
    enabled: bool,
    capsule: bool,
    fixed_width: Option<f32>,
) -> Response {
    pill_button_sized(
        ui,
        motion,
        theme,
        key,
        label,
        icon,
        primary,
        enabled,
        capsule,
        fixed_width,
        28.0,
    )
}

/// Borderless SwiftUI-style pill/rounded button with explicit height control.
#[allow(clippy::too_many_arguments)]
pub fn pill_button_sized(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    key: &str,
    label: &str,
    icon: Option<Icon>,
    primary: bool,
    enabled: bool,
    capsule: bool,
    fixed_width: Option<f32>,
    height: f32,
) -> Response {
    let fg = if !enabled {
        theme.text_tertiary
    } else if primary {
        theme.on_accent
    } else {
        theme.text_primary
    };

    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, fg));
    let icon_w = if icon.is_some() { 15.0 } else { 0.0 };
    let pad_x = 11.0;
    let width = match fixed_width {
        Some(w) => w,
        None => galley.size().x + icon_w + pad_x * 2.0,
    };

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);

    let hover_t = motion.animate(
        &format!("pill_hover:{key}"),
        if enabled && response.hovered() { 1.0 } else { 0.0 },
        SpringSpec::interactive(),
    );
    let scale = motion.animate(
        &format!("pill_scale:{key}"),
        if enabled && response.is_pointer_button_down_on() {
            0.965
        } else {
            1.0
        },
        SpringSpec::interactive(),
    );

    let fill = if !enabled {
        theme.control_disabled
    } else if primary {
        lerp_color(theme.accent, theme.accent_hover, hover_t)
    } else {
        lerp_color(theme.control_fill, theme.control_hover, hover_t)
    };

    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let cr = if capsule {
        CornerRadius::same((draw_rect.height() * 0.5).round() as u8)
    } else {
        CornerRadius::same(8)
    };
    ui.painter().rect_filled(draw_rect, cr, fill);

    let clipped = ui
        .painter()
        .with_clip_rect(draw_rect.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
    let content_w = galley.size().x + icon_w;
    let mut cursor_x = draw_rect.center().x - content_w * 0.5;
    if let Some(ic) = icon {
        let icon_rect =
            Rect::from_center_size(pos2(cursor_x + 5.5, draw_rect.center().y), Vec2::splat(11.5));
        icons::paint_icon(&clipped, icon_rect, ic, fg);
        cursor_x += icon_w;
    }

    let text_pos = pos2(cursor_x, draw_rect.center().y - galley.size().y * 0.5);
    clipped.galley(text_pos, galley.clone(), fg);
    if primary && enabled {
        clipped.galley(
            text_pos + vec2(0.35, 0.0),
            galley,
            with_alpha_scale(fg, 0.6),
        );
    }

    response
}

/// Borderless single-line text input styled with recessed surface fill and exact `outer_width`.
/// Strictly bounded to `outer_width` and intersected with parent clip rect so horizontal rows
/// NEVER overlap siblings and scrolled inputs NEVER bleed outside ScrollArea!
pub fn borderless_text_input(
    ui: &mut Ui,
    theme: &ResolvedTheme,
    text: &mut String,
    hint: &str,
    outer_width: f32,
    monospace: bool,
) -> Response {
    let font = FontId::new(
        12.0,
        if monospace {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        },
    );
    let pad_x = 9.0_f32;
    let outer_w = outer_width.max(40.0);
    let edit_w = (outer_w - pad_x * 2.0).max(20.0);
    let height = 28.0_f32;

    let (rect, _) = ui.allocate_exact_size(vec2(outer_w, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), theme.recessed_fill);

    let inner = Rect::from_min_max(
        pos2(rect.min.x + pad_x, rect.min.y + 3.0),
        pos2(
            (rect.max.x - pad_x).max(rect.min.x + pad_x + 4.0),
            rect.max.y - 3.0,
        ),
    );
    let mut inner_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    inner_ui.set_clip_rect(inner.intersect(ui.clip_rect()));
    inner_ui.add(
        egui::TextEdit::singleline(text)
            .frame(false)
            .background_color(Color32::TRANSPARENT)
            .font(font)
            .hint_text(egui::RichText::new(hint).color(theme.text_tertiary))
            .text_color(theme.text_primary)
            .desired_width(edit_w)
            .min_size(vec2(edit_w, 18.0)),
    )
}

/// Renders a tiny colored status dot + subtle dark/light neutral label pill
/// (strictly obeying UI design rules: neutral badge fill + `#D1D6E0`/`#374151` text + colored dot).
pub fn status_dot_pill(
    ui: &mut Ui,
    theme: &ResolvedTheme,
    dot_color: Color32,
    label: &str,
    monospace: bool,
) {
    let font = FontId::new(
        10.5,
        if monospace {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        },
    );
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, theme.text_badge));
    let w = 8.0 + 6.0 + 5.0 + galley.size().x + 8.0;
    let h = 20.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((h * 0.5).round() as u8),
        theme.badge_fill,
    );
    ui.painter()
        .circle_filled(pos2(rect.min.x + 10.5, rect.center().y), 3.0, dot_color);
    let text_pos = pos2(
        rect.min.x + 18.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, theme.text_badge);
}

pub fn paint_dot_at(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    painter.circle_filled(center, radius, color);
}
