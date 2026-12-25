use crate::icons::Icon;
use gpui::{BoxShadow, Hsla, Rgba, hsla, point, px};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSchemePreference {
    #[default]
    #[serde(alias = "system")]
    Light,
    Dark,
}

impl ColorSchemePreference {
    pub fn next(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Light => Icon::Sun,
            Self::Dark => Icon::Moon,
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// Helper converting 8-bit RGB to `Hsla`.
pub fn rgb_u8(r: u8, g: u8, b: u8) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

/// Helper converting 8-bit RGBA to `Hsla`.
pub fn rgba_u8(r: u8, g: u8, b: u8, a: u8) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    }
    .into()
}

/// SwiftUI-faithful borderless surface palette for Dark and Light appearances.
/// Enforces all 5 UI design rules: zero borders, elevated surfaces + soft multi-layer shadows,
/// neutral badges with tiny status dots, and solid Apple Blue + pure white active CTAs.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedTheme {
    pub is_dark: bool,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub on_accent: Hsla,
    pub canvas_bg: Hsla,
    pub comparison_bg: Hsla,
    pub hud_surface: Hsla,
    pub popover_surface: Hsla,
    pub side_panel_surface: Hsla,
    pub card_surface: Hsla,
    pub recessed_fill: Hsla,
    pub control_fill: Hsla,
    pub control_hover: Hsla,
    pub control_disabled: Hsla,
    pub badge_fill: Hsla,
    pub segment_thumb: Hsla,
    pub slider_track: Hsla,
    pub grabber_fill: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_badge: Hsla,
    pub text_tertiary: Hsla,
    pub status_green: Hsla,
    pub status_orange: Hsla,
    pub status_red: Hsla,
    pub selection_wash: Hsla,
    pub hover_wash: Hsla,
    pub selection_outline: Hsla,
    pub hover_outline: Hsla,
    pub knob_fill: Hsla,
}

impl ResolvedTheme {
    pub fn for_dark(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                accent: rgb_u8(10, 132, 255),        // #0A84FF
                accent_hover: rgb_u8(42, 150, 255),
                on_accent: rgb_u8(255, 255, 255),
                canvas_bg: rgb_u8(15, 23, 42),       // #0F172A
                comparison_bg: rgb_u8(18, 20, 26),   // #12141A
                hud_surface: rgba_u8(28, 30, 36, 246),
                popover_surface: rgba_u8(28, 30, 36, 248), // #1C1E24
                side_panel_surface: rgb_u8(28, 30, 36),    // #1C1E24
                card_surface: rgb_u8(37, 40, 48),          // #252830
                recessed_fill: rgb_u8(26, 28, 34),         // #1A1C22
                control_fill: rgb_u8(47, 51, 61),
                control_hover: rgb_u8(58, 63, 75),
                control_disabled: rgb_u8(34, 37, 45),
                badge_fill: rgb_u8(48, 52, 62),
                segment_thumb: rgb_u8(66, 71, 84),
                slider_track: rgb_u8(58, 63, 75),
                grabber_fill: rgb_u8(78, 84, 98),
                text_primary: rgb_u8(242, 244, 248),
                text_secondary: rgb_u8(156, 163, 178),
                text_badge: rgb_u8(209, 214, 224),
                text_tertiary: rgb_u8(104, 112, 128),
                status_green: rgb_u8(48, 209, 88),
                status_orange: rgb_u8(255, 159, 10),
                status_red: rgb_u8(255, 69, 58),
                selection_wash: rgba_u8(10, 132, 255, 24),
                hover_wash: rgba_u8(186, 202, 228, 16),
                selection_outline: rgb_u8(10, 132, 255),
                hover_outline: rgba_u8(10, 132, 255, 122),
                knob_fill: rgb_u8(255, 255, 255),
            }
        } else {
            Self {
                is_dark: false,
                accent: rgb_u8(0, 122, 255),         // #007AFF
                accent_hover: rgb_u8(0, 108, 232),
                on_accent: rgb_u8(255, 255, 255),
                canvas_bg: rgb_u8(248, 250, 252),    // #F8FAFC
                comparison_bg: rgb_u8(236, 239, 244),
                hud_surface: rgba_u8(248, 249, 251, 248),
                popover_surface: rgba_u8(248, 249, 251, 250), // #F8F9FB
                side_panel_surface: rgb_u8(248, 249, 251),    // #F8F9FB
                card_surface: rgb_u8(255, 255, 255),          // #FFFFFF
                recessed_fill: rgb_u8(235, 238, 243),         // #EBEEF3
                control_fill: rgb_u8(238, 241, 246),
                control_hover: rgb_u8(226, 231, 238),
                control_disabled: rgb_u8(242, 244, 248),
                badge_fill: rgb_u8(236, 239, 244),
                segment_thumb: rgb_u8(255, 255, 255),
                slider_track: rgb_u8(218, 223, 232),
                grabber_fill: rgb_u8(196, 202, 214),
                text_primary: rgb_u8(17, 24, 39),
                text_secondary: rgb_u8(107, 114, 128),
                text_badge: rgb_u8(55, 65, 81),
                text_tertiary: rgb_u8(156, 163, 175),
                status_green: rgb_u8(52, 199, 89),
                status_orange: rgb_u8(255, 149, 0),
                status_red: rgb_u8(255, 59, 48),
                selection_wash: rgba_u8(0, 122, 255, 18),
                hover_wash: rgba_u8(17, 24, 39, 10),
                selection_outline: rgb_u8(0, 122, 255),
                hover_outline: rgba_u8(0, 122, 255, 122),
                knob_fill: rgb_u8(255, 255, 255),
            }
        }
    }

    pub fn hud_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.42 } else { 0.12 }),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.24 } else { 0.06 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
            },
        ]
    }

    pub fn popover_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.50 } else { 0.14 }),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(32.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.30 } else { 0.08 }),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
            },
        ]
    }

    pub fn side_panel_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.38 } else { 0.10 }),
            offset: point(px(-4.0), px(0.0)),
            blur_radius: px(18.0),
            spread_radius: px(0.0),
        }]
    }

    pub fn card_shadows(&self, elevated: bool) -> Vec<BoxShadow> {
        let (alpha, blur) = if elevated {
            (if self.is_dark { 0.34 } else { 0.12 }, 12.0)
        } else {
            (if self.is_dark { 0.18 } else { 0.06 }, 8.0)
        };
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
        }]
    }

    pub fn segment_thumb_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.28 } else { 0.10 }),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
        }]
    }

    pub fn knob_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.38 } else { 0.18 }),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(5.0),
            spread_radius: px(0.0),
        }]
    }

    pub fn pill_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.30 } else { 0.12 }),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
        }]
    }
}

/// Resolves Studio's own chrome palette and the previewed app's palette.
///
/// The top-right appearance button only switches the previewed app theme. Studio's chrome
/// stays on the OS appearance so toggling the preview never repaints the editor UI itself.
pub fn resolve_studio_themes(
    pref: ColorSchemePreference,
    os_dark: bool,
) -> (ResolvedTheme, ResolvedTheme) {
    (
        ResolvedTheme::for_dark(os_dark),
        ResolvedTheme::for_dark(pref.is_dark()),
    )
}

pub fn parse_hex_rgba(raw: &str) -> Option<Rgba> {
    let hex = raw.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a: 1.0,
            })
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a: a as f32 / 255.0,
            })
        }
        _ => None,
    }
}

pub fn parse_hex_hsla(raw: &str) -> Option<Hsla> {
    parse_hex_rgba(raw).map(Into::into)
}

pub fn rgba_to_hex(c: Rgba) -> String {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

pub fn rgb_to_hsv(c: Rgba) -> (f32, f32, f32) {
    let r = c.r.clamp(0.0, 1.0);
    let g = c.g.clamp(0.0, 1.0);
    let b = c.b.clamp(0.0, 1.0);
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

pub fn hsv_to_rgba(h: f32, s: f32, v: f32, a: f32) -> Rgba {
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
    Rgba {
        r: (r1 + m).clamp(0.0, 1.0),
        g: (g1 + m).clamp(0.0, 1.0),
        b: (b1 + m).clamp(0.0, 1.0),
        a: a.clamp(0.0, 1.0),
    }
}

pub fn hsv_to_hsla(h: f32, s: f32, v: f32, a: f32) -> Hsla {
    hsv_to_rgba(h, s, v, a).into()
}

pub fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let ra: Rgba = a.into();
    let rb: Rgba = b.into();
    Rgba {
        r: ra.r + (rb.r - ra.r) * t,
        g: ra.g + (rb.g - ra.g) * t,
        b: ra.b + (rb.b - ra.b) * t,
        a: ra.a + (rb.a - ra.a) * t,
    }
    .into()
}

/// Queries the OS live modifier flags for the Option key where supported (macOS AppKit),
/// ensuring momentary Edit Mode cannot stay stuck if a `flagsChanged` event is missed.
#[cfg(target_os = "macos")]
pub fn live_os_option_key_pressed() -> Option<bool> {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags};

    Some(NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option))
}

#[cfg(not(target_os = "macos"))]
pub fn live_os_option_key_pressed() -> Option<bool> {
    None
}

/// Dispatches a synthetic macOS `NSEvent` (`NSFlagsChanged`) directly to the Refinel Studio
/// `NSWindow` during opt-in automated UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_option_modifier(alt: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let flags = if alt {
        NSEventModifierFlags::Option
    } else {
        NSEventModifierFlags::empty()
    };
    let empty = NSString::from_str("");
    if let Some(ev) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::FlagsChanged,
        NSPoint::new(0.0, 0.0),
        flags,
        0.0,
        win.windowNumber(),
        None,
        &empty,
        &empty,
        false,
        58,
    ) {
        win.sendEvent(&ev);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_option_modifier(_alt: bool) {}

/// Dispatches a synthetic macOS Return/Enter key press (`KeyDown` + `KeyUp`, keyCode 36) directly
/// to the Refinel Studio `NSWindow` during opt-in automated UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_enter_key() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let ret_str = NSString::from_str("\r");
    let w_num = win.windowNumber();
    for ev_type in [NSEventType::KeyDown, NSEventType::KeyUp] {
        if let Some(ev) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ev_type,
            NSPoint::new(0.0, 0.0),
            NSEventModifierFlags::empty(),
            0.0,
            w_num,
            None,
            &ret_str,
            &ret_str,
            false,
            36,
        ) {
            win.sendEvent(&ev);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_enter_key() {}

/// Dispatches a synthetic macOS Backspace/Delete key press (`KeyDown` + `KeyUp`, keyCode 51)
/// directly to the Refinel Studio `NSWindow` during opt-in automated UI tests
/// (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_backspace_key() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let bs_str = NSString::from_str("\u{7f}");
    let w_num = win.windowNumber();
    for ev_type in [NSEventType::KeyDown, NSEventType::KeyUp] {
        if let Some(ev) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ev_type,
            NSPoint::new(0.0, 0.0),
            NSEventModifierFlags::empty(),
            0.0,
            w_num,
            None,
            &bs_str,
            &bs_str,
            false,
            51,
        ) {
            win.sendEvent(&ev);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_backspace_key() {}

/// Dispatches synthetic macOS mouse move + right click `NSEvent`s directly to the Refinel Studio
/// `NSWindow` during opt-in automated UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_right_click(x: f64, y: f64, window_height: f64) {
    use objc2::encode::{Encoding, RefEncode};
    use objc2::rc::Retained;
    use objc2::{ClassType, MainThreadMarker, msg_send};
    use objc2_app_kit::{NSApplication, NSEvent};
    use std::ffi::c_void;

    #[repr(C)]
    struct RawCgEvent {
        _priv: [u8; 0],
    }

    unsafe impl RefEncode for RawCgEvent {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }

    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CgRect;
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            mouse_cursor_position: CgPoint,
            mouse_button: u32,
        ) -> *mut RawCgEvent;
        fn CFRelease(cf: *const c_void);
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let target_loc_y = (window_height - y).max(0.0);
    unsafe {
        let main_bounds = CGDisplayBounds(CGMainDisplayID());
        let win_frame = win.frame();
        let content_rect = win.contentRectForFrameRect(win_frame);
        let screen_pt = CgPoint {
            x: content_rect.origin.x + x,
            y: main_bounds.size.height - (content_rect.origin.y + target_loc_y),
        };
        let fallback_pt = CgPoint {
            x,
            y: main_bounds.size.height - target_loc_y,
        };
        // kCGEventRightMouseDown = 3, kCGEventRightMouseUp = 4, kCGMouseButtonRight = 1
        for mouse_type in [3_u32, 4_u32] {
            let cg_ev = CGEventCreateMouseEvent(std::ptr::null(), mouse_type, screen_pt, 1);
            if cg_ev.is_null() {
                continue;
            }
            let ns_ev: Option<Retained<NSEvent>> =
                msg_send![NSEvent::class(), eventWithCGEvent: cg_ev];
            CFRelease(cg_ev.cast());
            if let Some(ev) = ns_ev {
                let loc = ev.locationInWindow();
                let ev = if (loc.x - x).abs() > 1.0 || (loc.y - target_loc_y).abs() > 1.0 {
                    let cg2 =
                        CGEventCreateMouseEvent(std::ptr::null(), mouse_type, fallback_pt, 1);
                    if !cg2.is_null() {
                        let ns2: Option<Retained<NSEvent>> =
                            msg_send![NSEvent::class(), eventWithCGEvent: cg2];
                        CFRelease(cg2.cast());
                        ns2.unwrap_or(ev)
                    } else {
                        ev
                    }
                } else {
                    ev
                };
                win.sendEvent(&ev);
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_right_click(_x: f64, _y: f64, _window_height: f64) {}

/// Dispatches synthetic macOS mouse move + left click `NSEvent`s directly to the Refinel Studio
/// `NSWindow` during opt-in automated UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
fn dispatch_ui_test_left_click_with_count(
    x: f64,
    y: f64,
    window_height: f64,
    alt: bool,
    click_count: isize,
) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let flags = if alt {
        NSEventModifierFlags::Option
    } else {
        NSEventModifierFlags::empty()
    };
    let loc = NSPoint::new(x, (window_height - y).max(0.0));
    let w_num = win.windowNumber();
    for (ev_type, event_click_count, pressure) in [
        (NSEventType::MouseMoved, 0_isize, 0.0_f32),
        (NSEventType::LeftMouseDown, click_count, 1.0_f32),
        (NSEventType::LeftMouseUp, click_count, 0.0_f32),
    ] {
        if let Some(ev) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            ev_type,
            loc,
            flags,
            0.0,
            w_num,
            None,
            0,
            event_click_count,
            pressure,
        ) {
            win.sendEvent(&ev);
        }
    }
}

#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_left_click(x: f64, y: f64, window_height: f64, alt: bool) {
    dispatch_ui_test_left_click_with_count(x, y, window_height, alt, 1);
}

#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_double_click(x: f64, y: f64, window_height: f64, alt: bool) {
    dispatch_ui_test_left_click_with_count(x, y, window_height, alt, 1);
    dispatch_ui_test_left_click_with_count(x, y, window_height, alt, 2);
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_left_click(_x: f64, _y: f64, _window_height: f64, _alt: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_double_click(_x: f64, _y: f64, _window_height: f64, _alt: bool) {}

/// Pointer event kind for synthetic UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTestPointerEvent {
    Move,
    LeftDown,
    LeftDrag,
    LeftUp,
}

/// Dispatches a single synthetic macOS pointer `NSEvent` directly to the Refinel Studio `NSWindow`.
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_pointer(
    kind: UiTestPointerEvent,
    x: f64,
    y: f64,
    window_height: f64,
) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };
    let loc = NSPoint::new(x, (window_height - y).max(0.0));
    let w_num = win.windowNumber();
    let (ev_type, click_count, pressure) = match kind {
        UiTestPointerEvent::Move => (NSEventType::MouseMoved, 0, 0.0_f32),
        UiTestPointerEvent::LeftDown => (NSEventType::LeftMouseDown, 1, 1.0_f32),
        UiTestPointerEvent::LeftDrag => (NSEventType::LeftMouseDragged, 1, 1.0_f32),
        UiTestPointerEvent::LeftUp => (NSEventType::LeftMouseUp, 1, 0.0_f32),
    };
    if let Some(ev) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        ev_type,
        loc,
        NSEventModifierFlags::empty(),
        0.0,
        w_num,
        None,
        0,
        click_count,
        pressure,
    ) {
        win.sendEvent(&ev);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_pointer(
    _kind: UiTestPointerEvent,
    _x: f64,
    _y: f64,
    _window_height: f64,
) {
}

/// Dispatches a synthetic macOS `NSScrollWheel` `NSEvent` directly to the Refinel Studio
/// content view during opt-in automated UI tests (`REFINEL_UI_TEST_SCRIPT`).
#[cfg(target_os = "macos")]
pub fn dispatch_ui_test_scroll_wheel(x: f64, y: f64, window_height: f64, delta_y: f32) {
    use objc2::encode::{Encoding, RefEncode};
    use objc2::rc::Retained;
    use objc2::{ClassType, MainThreadMarker, msg_send};
    use objc2_app_kit::{NSApplication, NSEvent};
    use std::ffi::c_void;

    #[repr(C)]
    struct RawCgEvent {
        _priv: [u8; 0],
    }

    unsafe impl RefEncode for RawCgEvent {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }

    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CgRect;
        fn CGEventCreateScrollWheelEvent2(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            wheel2: i32,
            wheel3: i32,
        ) -> *mut RawCgEvent;
        fn CGEventSetLocation(event: *mut RawCgEvent, location: CgPoint);
        fn CFRelease(cf: *const c_void);
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(win) = app.windows().firstObject() else {
        return;
    };

    let target_loc_y = (window_height - y).max(0.0);
    unsafe {
        let main_bounds = CGDisplayBounds(CGMainDisplayID());
        let win_frame = win.frame();
        let content_rect = win.contentRectForFrameRect(win_frame);
        let cg_ev = CGEventCreateScrollWheelEvent2(
            std::ptr::null(),
            0, // kCGScrollEventUnitPixel
            1,
            delta_y.round() as i32,
            0,
            0,
        );
        if cg_ev.is_null() {
            return;
        }
        // Check if eventWithCGEvent returns window-local or screen coordinates.
        CGEventSetLocation(
            cg_ev,
            CgPoint {
                x: content_rect.origin.x + x,
                y: main_bounds.size.height - (content_rect.origin.y + target_loc_y),
            },
        );
        let ns_ev: Option<Retained<NSEvent>> =
            msg_send![NSEvent::class(), eventWithCGEvent: cg_ev];
        CFRelease(cg_ev.cast());
        if let Some(ev) = ns_ev {
            let loc = ev.locationInWindow();
            // If windowNumber is 0, NSEvent.locationInWindow returns AppKit screen coords;
            // re-create CGEvent in direct window coords so GPUI receives (x, target_loc_y).
            let ev = if (loc.x - x).abs() > 1.0 || (loc.y - target_loc_y).abs() > 1.0 {
                let cg2 = CGEventCreateScrollWheelEvent2(
                    std::ptr::null(),
                    0,
                    1,
                    delta_y.round() as i32,
                    0,
                    0,
                );
                if !cg2.is_null() {
                    CGEventSetLocation(
                        cg2,
                        CgPoint {
                            x,
                            y: main_bounds.size.height - target_loc_y,
                        },
                    );
                    let ns2: Option<Retained<NSEvent>> =
                        msg_send![NSEvent::class(), eventWithCGEvent: cg2];
                    CFRelease(cg2.cast());
                    ns2.unwrap_or(ev)
                } else {
                    ev
                }
            } else {
                ev
            };
            win.sendEvent(&ev);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn dispatch_ui_test_scroll_wheel(_x: f64, _y: f64, _window_height: f64, _delta_y: f32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_hsv_roundtrip() {
        let blue = parse_hex_rgba("#2563EB").expect("valid hex");
        assert_eq!(rgba_to_hex(blue), "#2563EB");
        let (h, s, v) = rgb_to_hsv(blue);
        let back = hsv_to_rgba(h, s, v, 1.0);
        assert_eq!(rgba_to_hex(back), "#2563EB");
    }

    #[test]
    fn chrome_theme_ignores_preview_preference() {
        for pref in [ColorSchemePreference::Light, ColorSchemePreference::Dark] {
            let (chrome, preview) = resolve_studio_themes(pref, true);
            assert!(chrome.is_dark);
            assert_eq!(preview.is_dark, pref.is_dark());

            let (chrome, preview) = resolve_studio_themes(pref, false);
            assert!(!chrome.is_dark);
            assert_eq!(preview.is_dark, pref.is_dark());
        }
    }

    #[test]
    fn color_scheme_preference_toggles_between_light_and_dark() {
        assert_eq!(ColorSchemePreference::default(), ColorSchemePreference::Light);
        assert_eq!(
            ColorSchemePreference::Light.next(),
            ColorSchemePreference::Dark
        );
        assert_eq!(
            ColorSchemePreference::Dark.next(),
            ColorSchemePreference::Light
        );
        assert_eq!(ColorSchemePreference::Light.icon(), Icon::Sun);
        assert_eq!(ColorSchemePreference::Dark.icon(), Icon::Moon);
    }
}
