use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, canvas, point, prelude::*, px};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;

thread_local! {
    static EXPANDED_ICON_PATHS: RefCell<HashMap<(&'static str, usize), Rc<Vec<Vec<f32>>>>> =
        RefCell::new(HashMap::new());
}

fn expanded_icon_paths(icon_name: &'static str, path_index: usize, d: &str) -> Rc<Vec<Vec<f32>>> {
    let key = (icon_name, path_index);
    EXPANDED_ICON_PATHS.with(|cache| {
        if let Some(found) = cache.borrow().get(&key) {
            return Rc::clone(found);
        }
        let parsed = Rc::new(refinel_core::expand_icon_path(d));
        cache.borrow_mut().insert(key, Rc::clone(&parsed));
        parsed
    })
}

/// Lucide-style 24x24 normalized vector icons painted directly via GPUI `PathBuilder` + `canvas()`.
/// Zero bundled Apple/SF icon assets; covers all Studio UI icons AND all 15 Refinel `:icon/<name>` icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // Studio chrome & inspector icons
    Pointer,
    Edit,
    Undo,
    Redo,
    Sun,
    Moon,
    Devices,
    Smartphone,
    Tablet,
    Laptop,
    Monitor,
    Proportions,
    Maximize,
    RotateDevice,
    SidebarLeft,
    SidebarRight,
    FloatPanel,
    CloseX,
    Sparkles,
    ArrowUp,
    Play,
    Pause,
    StopSquare,
    Check,
    Plus,
    Trash,
    Columns,
    OsCube,
    MockFlask,
    CodeAction,
    Wifi,
    Lock,
    ChevronUpDown,
    ChevronRight,
    ChevronDown,
    NodeVStack,
    NodeHStack,
    NodeBox,
    NodeText,
    NodeButton,
    NodeTextField,
    NodeIf,
    NodeFor,
    // Inspector category icons
    Palette,
    Spacing,
    Dimensions,
    Appearance,
    // Abstract Refinel `:icon/<name>` icons (legacy enum kept for chrome compatibility)
    Copy,
    Search,
    Settings,
    ArrowLeft,
    ArrowRight,
    Refresh,
    RotateCcw,
    Share,
    Heart,
    Star,
    Info,
}

pub const LEGACY_ABSTRACT_ICON_NAMES: &[&str] = &[
    "copy",
    "plus",
    "check",
    "trash",
    "edit",
    "search",
    "settings",
    "close",
    "arrow-right",
    "sparkles",
    "refresh",
    "share",
    "heart",
    "star",
    "info",
];

pub fn abstract_icon_names() -> &'static [&'static str] {
    refinel_core::known_icons()
}

/// All icons can be rendered from the bundled Lucide catalog, including every legacy name.
pub fn icon_for_name(name: &str) -> Option<Icon> {
    if let Some(icon) = refinel_core::canonical_icon_name(name) {
        // Map to a compatible enum variant only when useful; generic painting uses the catalog.
        let _ = icon;
    }
    Icon::from_abstract_name(name)
}

impl Icon {
    pub fn for_view_kind(kind: refinel_core::ast::ViewKind) -> Self {
        use refinel_core::ast::ViewKind;
        match kind {
            ViewKind::VStack => Self::NodeVStack,
            ViewKind::HStack => Self::NodeHStack,
            ViewKind::ZStack
            | ViewKind::Box
            | ViewKind::Grid
            | ViewKind::Span
            | ViewKind::Image
            | ViewKind::Icon
            | ViewKind::Toggle
            | ViewKind::Checkbox
            | ViewKind::Slider
            | ViewKind::Select
            | ViewKind::DatePicker
            | ViewKind::Spinner
            | ViewKind::Divider
            | ViewKind::Spacer
            | ViewKind::Progress
            | ViewKind::Segmented
            | ViewKind::Stepper
            | ViewKind::Alert
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::RadioGroup
            | ViewKind::Disclosure
            | ViewKind::DisclosureHeader
            | ViewKind::Option => Self::NodeBox,
            ViewKind::Text | ViewKind::Link => Self::NodeText,
            ViewKind::Button => Self::NodeButton,
            ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField => {
                Self::NodeTextField
            }
            ViewKind::If => Self::NodeIf,
            ViewKind::For => Self::NodeFor,
        }
    }

    pub fn for_node_kind(kind: &str) -> Self {
        match refinel_core::ast::ViewKind::from_tag(kind) {
            Some(view_kind) => Self::for_view_kind(view_kind),
            None => Self::NodeBox,
        }
    }

    pub fn from_abstract_name(name: &str) -> Option<Self> {
        let clean = name
            .trim()
            .trim_start_matches(':')
            .strip_prefix("icon/")
            .unwrap_or(name.trim().trim_start_matches(':'));
        match clean {
            "copy" => Some(Self::Copy),
            "plus" => Some(Self::Plus),
            "check" => Some(Self::Check),
            "trash" => Some(Self::Trash),
            "edit" => Some(Self::Edit),
            "search" => Some(Self::Search),
            "settings" => Some(Self::Settings),
            "close" => Some(Self::CloseX),
            "arrow-right" => Some(Self::ArrowRight),
            "sparkles" => Some(Self::Sparkles),
            "refresh" => Some(Self::Refresh),
            "share" => Some(Self::Share),
            "heart" => Some(Self::Heart),
            "star" => Some(Self::Star),
            "info" => Some(Self::Info),
            _ => None,
        }
    }
}

/// Renders a crisp Lucide 24x24 vector icon as a GPUI element.
pub fn lucide_icon(icon: Icon, size: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_icon(window, bounds, icon, color);
        },
    )
    .w(px(size))
    .h(px(size))
    .flex_shrink_0()
}

pub fn paint_icon(window: &mut Window, bounds: Bounds<Pixels>, icon: Icon, color: Hsla) {
    // Chrome icons without a Lucide catalog equivalent keep their hand-tuned geometry.
    if icon.is_chrome_only() {
        paint_builtin_chrome_icon(window, bounds, icon, color);
        return;
    }
    if let Some(catalog_name) = icon.catalog_name()
        && paint_catalog_icon(window, bounds, catalog_name, color)
    {
        return;
    }
    paint_builtin_chrome_icon(window, bounds, icon, color);
}

impl Icon {
    fn catalog_name(self) -> Option<&'static str> {
        match self {
            Self::Edit => Some("square-pen"),
            Self::Play => Some("play"),
            Self::Pause => Some("pause"),
            Self::CloseX => Some("x"),
            Self::Sparkles => Some("sparkles"),
            Self::Appearance => Some("paintbrush"),
            Self::Check => Some("check"),
            Self::Plus => Some("plus"),
            Self::Trash => Some("trash"),
            Self::Copy => Some("copy"),
            Self::Search => Some("search"),
            Self::Settings => Some("settings"),
            Self::ArrowRight => Some("arrow-right"),
            Self::Refresh | Self::RotateCcw => Some("refresh-cw"),
            Self::Share => Some("share"),
            Self::Heart => Some("heart"),
            Self::Star => Some("star"),
            Self::Info => Some("info"),
            Self::Devices => Some("tablet-smartphone"),
            Self::Smartphone => Some("smartphone"),
            Self::Tablet => Some("tablet"),
            Self::Laptop => Some("laptop"),
            Self::Monitor => Some("monitor"),
            Self::Proportions => Some("proportions"),
            Self::Maximize => Some("maximize-2"),
            Self::RotateDevice => Some("rotate-cw-square"),
            _ => None,
        }
    }

    fn is_chrome_only(self) -> bool {
        matches!(
            self,
            Self::Pointer
                | Self::Undo
                | Self::Redo
                | Self::Sun
                | Self::Moon
                | Self::SidebarLeft
                | Self::SidebarRight
                | Self::FloatPanel
                | Self::ArrowUp
                | Self::StopSquare
                | Self::Columns
                | Self::OsCube
                | Self::MockFlask
                | Self::CodeAction
                | Self::Wifi
                | Self::Lock
                | Self::ChevronUpDown
                | Self::ChevronRight
                | Self::ChevronDown
                | Self::NodeVStack
                | Self::NodeHStack
                | Self::NodeBox
                | Self::NodeText
                | Self::NodeButton
                | Self::NodeTextField
                | Self::NodeIf
                | Self::NodeFor
                | Self::Palette
                | Self::Spacing
                | Self::Dimensions
        )
    }
}

/// Renders any bundled Lucide icon by canonical name (or alias), falling back gracefully when unknown.
pub fn catalog_icon(name: &str, size: f32, color: Hsla) -> impl IntoElement {
    let owned = name.to_string();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if !paint_catalog_icon(window, bounds, &owned, color) {
                // Last-resort info glyph so malformed names never render blank.
                let _ = paint_catalog_icon(window, bounds, "info", color);
            }
        },
    )
    .w(px(size))
    .h(px(size))
    .flex_shrink_0()
}

/// Renders a Lucide catalog icon with optional scale and clockwise rotation (in degrees).
pub fn catalog_icon_transformed(
    name: &str,
    size: f32,
    color: Hsla,
    scale: f32,
    rotate_deg: f32,
) -> impl IntoElement {
    let owned = name.to_string();
    let scaled_box = (size * scale.max(0.05)).max(2.0);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if !paint_catalog_icon_transformed(window, bounds, &owned, color, rotate_deg) {
                let _ = paint_catalog_icon_transformed(window, bounds, "info", color, rotate_deg);
            }
        },
    )
    .w(px(scaled_box))
    .h(px(scaled_box))
    .flex_shrink_0()
}

/// Paints a Lucide catalog icon into `bounds`; returns false when the icon name is unknown.
pub fn paint_catalog_icon(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    name: &str,
    color: Hsla,
) -> bool {
    paint_catalog_icon_transformed(window, bounds, name, color, 0.0)
}

/// Paints a Lucide catalog icon into `bounds` rotated clockwise by `rotate_deg` degrees.
pub fn paint_catalog_icon_transformed(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    name: &str,
    color: Hsla,
    rotate_deg: f32,
) -> bool {
    let Some(entry) = refinel_core::lookup_lucide_icon(name) else {
        return false;
    };
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let size = bw.min(bh).max(2.0);
    let ox = f32::from(bounds.origin.x) + (bw - size) * 0.5;
    let oy = f32::from(bounds.origin.y) + (bh - size) * 0.5;
    let stroke_w = (size * 0.0833).clamp(1.0, 2.2);
    let rad = rotate_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let has_rot = rotate_deg.abs() > 0.001;
    let map_pt = |x: f32, y: f32| {
        let (rx, ry) = if has_rot {
            let dx = x - 12.0;
            let dy = y - 12.0;
            (
                12.0 + dx * cos_r - dy * sin_r,
                12.0 + dx * sin_r + dy * cos_r,
            )
        } else {
            (x, y)
        };
        point(px(ox + (rx / 24.0) * size), px(oy + (ry / 24.0) * size))
    };
    for (path_index, path) in entry.paths.iter().enumerate() {
        let cmds = expanded_icon_paths(entry.name, path_index, path.d);
        let mut stroke_builder = PathBuilder::stroke(px(stroke_w));
        let mut fill_builder = PathBuilder::fill();
        let mut any = false;
        for cmd in cmds.iter() {
            let op = cmd[0] as u8 as char;
            match op {
                'M' => {
                    let pt = map_pt(cmd[1], cmd[2]);
                    if path.filled {
                        fill_builder.move_to(pt);
                    } else {
                        stroke_builder.move_to(pt);
                    }
                    any = true;
                }
                'L' => {
                    let pt = map_pt(cmd[1], cmd[2]);
                    if path.filled {
                        fill_builder.line_to(pt);
                    } else {
                        stroke_builder.line_to(pt);
                    }
                    any = true;
                }
                'C' => {
                    let c1 = map_pt(cmd[1], cmd[2]);
                    let c2 = map_pt(cmd[3], cmd[4]);
                    let to = map_pt(cmd[5], cmd[6]);
                    if path.filled {
                        fill_builder.cubic_bezier_to(to, c1, c2);
                    } else {
                        stroke_builder.cubic_bezier_to(to, c1, c2);
                    }
                    any = true;
                }
                'Z' => {
                    if path.filled {
                        fill_builder.close();
                    } else {
                        stroke_builder.close();
                    }
                }
                _ => {}
            }
        }
        if !any {
            continue;
        }
        let builder = if path.filled {
            fill_builder
        } else {
            stroke_builder
        };
        if let Ok(built) = builder.build() {
            window.paint_path(built, color);
        }
    }
    true
}

fn paint_builtin_chrome_icon(window: &mut Window, bounds: Bounds<Pixels>, icon: Icon, color: Hsla) {
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let size = bw.min(bh).max(6.0);
    let ox = f32::from(bounds.origin.x) + (bw - size) * 0.5;
    let oy = f32::from(bounds.origin.y) + (bh - size) * 0.5;
    let stroke_w = (size * 0.092).clamp(1.15, 1.85);

    let p = |x: f32, y: f32| -> Point<Pixels> {
        point(px(ox + (x / 24.0) * size), px(oy + (y / 24.0) * size))
    };
    let s = |v: f32| -> f32 { (v / 24.0) * size };

    let paint_stroke = |window: &mut Window, pts: &[Point<Pixels>], closed: bool| {
        if pts.len() < 2 {
            return;
        }
        let mut b = PathBuilder::stroke(px(stroke_w));
        b.move_to(pts[0]);
        for pt in &pts[1..] {
            b.line_to(*pt);
        }
        if closed {
            b.close();
        }
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    };

    let paint_fill = |window: &mut Window, pts: &[Point<Pixels>]| {
        if pts.len() < 3 {
            return;
        }
        let mut b = PathBuilder::fill();
        b.move_to(pts[0]);
        for pt in &pts[1..] {
            b.line_to(*pt);
        }
        b.close();
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    };

    let paint_circle_fill = |window: &mut Window, cx: f32, cy: f32, r_units: f32| {
        let segs = 14;
        let pts: Vec<Point<Pixels>> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                p(cx + r_units * a.cos(), cy + r_units * a.sin())
            })
            .collect();
        paint_fill(window, &pts);
    };

    let paint_circle_stroke = |window: &mut Window, cx: f32, cy: f32, r_units: f32| {
        let segs = 24;
        let pts: Vec<Point<Pixels>> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                p(cx + r_units * a.cos(), cy + r_units * a.sin())
            })
            .collect();
        paint_stroke(window, &pts, true);
    };

    let paint_rounded_rect_stroke =
        |window: &mut Window, x0: f32, y0: f32, x1: f32, y1: f32, r_u: f32| {
            let r = r_u.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
            let mut pts = Vec::with_capacity(24);
            let corners = [
                (x1 - r, y0 + r, -PI * 0.5, 0.0),
                (x1 - r, y1 - r, 0.0, PI * 0.5),
                (x0 + r, y1 - r, PI * 0.5, PI),
                (x0 + r, y0 + r, PI, PI * 1.5),
            ];
            for (cx, cy, a0, a1) in corners {
                for step in 0..=4 {
                    let t = step as f32 / 4.0;
                    let a = a0 + (a1 - a0) * t;
                    pts.push(p(cx + r * a.cos(), cy + r * a.sin()));
                }
            }
            paint_stroke(window, &pts, true);
        };

    let arc_pts = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32, segs: usize| -> Vec<Point<Pixels>> {
        (0..=segs)
            .map(|i| {
                let t = i as f32 / segs as f32;
                let a = a0 + (a1 - a0) * t;
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };

    let _ = s;

    match icon {
        Icon::Pointer => {
            paint_stroke(
                window,
                &[
                    p(5.5, 3.5),
                    p(5.5, 19.2),
                    p(9.8, 15.2),
                    p(12.6, 20.5),
                    p(15.0, 19.3),
                    p(12.2, 14.0),
                    p(18.0, 13.8),
                ],
                true,
            );
        }
        Icon::Edit => {
            paint_stroke(
                window,
                &[
                    p(16.8, 4.0),
                    p(20.0, 7.2),
                    p(8.4, 18.8),
                    p(4.2, 19.8),
                    p(5.2, 15.6),
                ],
                true,
            );
            paint_stroke(window, &[p(14.2, 6.6), p(17.4, 9.8)], false);
        }
        Icon::Undo => {
            paint_stroke(window, &[p(9.0, 13.5), p(4.5, 9.0), p(9.0, 4.5)], false);
            let mut curve = vec![p(4.8, 9.0), p(14.8, 9.0)];
            curve.extend(arc_pts(14.8, 14.0, 5.0, -PI * 0.5, PI * 0.5, 12));
            curve.push(p(11.0, 19.0));
            paint_stroke(window, &curve, false);
        }
        Icon::Redo => {
            paint_stroke(window, &[p(15.0, 13.5), p(19.5, 9.0), p(15.0, 4.5)], false);
            let mut curve = vec![p(19.2, 9.0), p(9.2, 9.0)];
            curve.extend(arc_pts(9.2, 14.0, 5.0, -PI * 0.5, -PI * 1.5, 12));
            curve.push(p(13.0, 19.0));
            paint_stroke(window, &curve, false);
        }
        Icon::Sun => {
            paint_circle_stroke(window, 12.0, 12.0, 4.2);
            for i in 0..8 {
                let angle = (i as f32 / 8.0) * TAU;
                paint_stroke(
                    window,
                    &[
                        p(12.0 + 7.4 * angle.cos(), 12.0 + 7.4 * angle.sin()),
                        p(12.0 + 9.8 * angle.cos(), 12.0 + 9.8 * angle.sin()),
                    ],
                    false,
                );
            }
        }
        Icon::Moon => {
            let (c1x, c1y, r1) = (12.4_f32, 12.4_f32, 8.0_f32);
            let (c2x, c2y, r2) = (16.4_f32, 8.4_f32, 6.2_f32);
            let dx = c2x - c1x;
            let dy = c2y - c1y;
            let d = dx.hypot(dy);
            let dir = dy.atan2(dx);
            let cos_a = ((r1 * r1 + d * d - r2 * r2) / (2.0 * r1 * d)).clamp(-1.0, 1.0);
            let alpha = cos_a.acos();
            let mut pts = arc_pts(c1x, c1y, r1, dir + alpha, dir - alpha + TAU, 18);
            let p_top_x = c1x + r1 * (dir - alpha).cos();
            let p_top_y = c1y + r1 * (dir - alpha).sin();
            let p_right_x = c1x + r1 * (dir + alpha).cos();
            let p_right_y = c1y + r1 * (dir + alpha).sin();
            let b_start = (p_top_y - c2y).atan2(p_top_x - c2x);
            let mut b_end = (p_right_y - c2y).atan2(p_right_x - c2x);
            if b_end > b_start {
                b_end -= TAU;
            }
            let inner = arc_pts(c2x, c2y, r2, b_start, b_end, 12);
            if inner.len() > 2 {
                pts.extend_from_slice(&inner[1..inner.len() - 1]);
            }
            paint_stroke(window, &pts, true);
        }
        Icon::SidebarLeft => {
            paint_rounded_rect_stroke(window, 3.0, 4.5, 21.0, 19.5, 2.6);
            paint_stroke(window, &[p(9.5, 4.8), p(9.5, 19.2)], false);
            paint_stroke(window, &[p(5.2, 8.8), p(7.0, 8.8)], false);
            paint_stroke(window, &[p(5.2, 12.2), p(7.0, 12.2)], false);
        }
        Icon::SidebarRight => {
            paint_rounded_rect_stroke(window, 3.0, 4.5, 21.0, 19.5, 2.6);
            paint_stroke(window, &[p(14.5, 4.8), p(14.5, 19.2)], false);
            paint_stroke(window, &[p(17.0, 8.8), p(18.8, 8.8)], false);
            paint_stroke(window, &[p(17.0, 12.2), p(18.8, 12.2)], false);
        }
        Icon::FloatPanel => {
            paint_stroke(
                window,
                &[
                    p(8.5, 14.5),
                    p(4.0, 14.5),
                    p(4.0, 4.5),
                    p(16.0, 4.5),
                    p(16.0, 9.0),
                ],
                false,
            );
            paint_rounded_rect_stroke(window, 8.5, 9.0, 20.5, 19.5, 2.2);
        }
        Icon::CloseX => {
            paint_stroke(window, &[p(6.5, 6.5), p(17.5, 17.5)], false);
            paint_stroke(window, &[p(17.5, 6.5), p(6.5, 17.5)], false);
        }
        Icon::Sparkles => {
            let tips = [(10.5, 3.0), (18.5, 11.5), (10.5, 20.0), (2.5, 11.5)];
            let (cx, cy) = (10.5_f32, 11.5_f32);
            let mut star = Vec::with_capacity(24);
            for i in 0..4 {
                let (x0, y0) = tips[i];
                let (x1, y1) = tips[(i + 1) % 4];
                for step in 0..6 {
                    let t = step as f32 / 6.0;
                    let mt = 1.0 - t;
                    let x = mt * mt * x0 + 2.0 * mt * t * cx + t * t * x1;
                    let y = mt * mt * y0 + 2.0 * mt * t * cy + t * t * y1;
                    star.push(p(x, y));
                }
            }
            paint_stroke(window, &star, true);
            paint_stroke(window, &[p(19.0, 3.5), p(19.0, 7.5)], false);
            paint_stroke(window, &[p(17.0, 5.5), p(21.0, 5.5)], false);
        }
        Icon::ArrowUp => {
            paint_stroke(window, &[p(12.0, 19.0), p(12.0, 5.5)], false);
            paint_stroke(window, &[p(6.5, 11.0), p(12.0, 5.5), p(17.5, 11.0)], false);
        }
        Icon::StopSquare => {
            let (x0, y0, x1, y1, r) = (6.8_f32, 6.8_f32, 17.2_f32, 17.2_f32, 2.2_f32);
            let mut pts = Vec::with_capacity(20);
            let corners = [
                (x1 - r, y0 + r, -PI * 0.5, 0.0),
                (x1 - r, y1 - r, 0.0, PI * 0.5),
                (x0 + r, y1 - r, PI * 0.5, PI),
                (x0 + r, y0 + r, PI, PI * 1.5),
            ];
            for (cx, cy, a0, a1) in corners {
                for step in 0..=3 {
                    let t = step as f32 / 3.0;
                    let a = a0 + (a1 - a0) * t;
                    pts.push(p(cx + r * a.cos(), cy + r * a.sin()));
                }
            }
            paint_fill(window, &pts);
        }
        Icon::Check => {
            paint_stroke(window, &[p(5.0, 12.5), p(10.0, 17.5), p(19.2, 6.8)], false);
        }
        Icon::Plus => {
            paint_stroke(window, &[p(12.0, 5.5), p(12.0, 18.5)], false);
            paint_stroke(window, &[p(5.5, 12.0), p(18.5, 12.0)], false);
        }
        Icon::Trash => {
            paint_stroke(window, &[p(4.5, 6.8), p(19.5, 6.8)], false);
            paint_stroke(
                window,
                &[p(9.0, 6.8), p(9.5, 4.2), p(14.5, 4.2), p(15.0, 6.8)],
                false,
            );
            paint_stroke(
                window,
                &[p(6.8, 6.8), p(7.6, 19.5), p(16.4, 19.5), p(17.2, 6.8)],
                false,
            );
            paint_stroke(window, &[p(10.2, 10.6), p(10.4, 16.0)], false);
            paint_stroke(window, &[p(13.8, 10.6), p(13.6, 16.0)], false);
        }
        Icon::Columns => {
            paint_rounded_rect_stroke(window, 3.5, 4.5, 20.5, 19.5, 2.6);
            paint_stroke(window, &[p(12.0, 4.8), p(12.0, 19.2)], false);
        }
        Icon::OsCube => {
            paint_stroke(
                window,
                &[
                    p(12.0, 3.0),
                    p(20.0, 7.5),
                    p(20.0, 16.5),
                    p(12.0, 21.0),
                    p(4.0, 16.5),
                    p(4.0, 7.5),
                ],
                true,
            );
            paint_stroke(window, &[p(4.2, 7.6), p(12.0, 12.0), p(19.8, 7.6)], false);
            paint_stroke(window, &[p(12.0, 12.0), p(12.0, 20.8)], false);
        }
        Icon::MockFlask => {
            paint_stroke(window, &[p(9.0, 3.8), p(15.0, 3.8)], false);
            paint_stroke(
                window,
                &[
                    p(10.0, 3.8),
                    p(10.0, 9.6),
                    p(5.0, 18.6),
                    p(6.0, 20.0),
                    p(18.0, 20.0),
                    p(19.0, 18.6),
                    p(14.0, 9.6),
                    p(14.0, 3.8),
                ],
                false,
            );
            paint_stroke(window, &[p(7.4, 15.2), p(16.6, 15.2)], false);
        }
        Icon::CodeAction => {
            paint_stroke(window, &[p(4.5, 7.0), p(10.5, 12.0), p(4.5, 17.0)], false);
            paint_stroke(window, &[p(12.5, 17.0), p(19.5, 17.0)], false);
        }
        Icon::Wifi => {
            paint_stroke(
                window,
                &arc_pts(12.0, 18.0, 11.0, -PI * 0.78, -PI * 0.22, 12),
                false,
            );
            paint_stroke(
                window,
                &arc_pts(12.0, 18.0, 7.2, -PI * 0.76, -PI * 0.24, 10),
                false,
            );
            paint_stroke(
                window,
                &arc_pts(12.0, 18.0, 3.6, -PI * 0.74, -PI * 0.26, 8),
                false,
            );
            paint_circle_fill(window, 12.0, 18.5, 1.35);
        }
        Icon::Lock => {
            paint_rounded_rect_stroke(window, 5.0, 11.0, 19.0, 20.0, 2.2);
            let mut shackle = vec![p(8.0, 11.0)];
            shackle.extend(arc_pts(12.0, 8.2, 4.0, PI, TAU, 14));
            shackle.push(p(16.0, 11.0));
            paint_stroke(window, &shackle, false);
        }
        Icon::ChevronUpDown => {
            paint_stroke(window, &[p(7.5, 9.2), p(12.0, 5.0), p(16.5, 9.2)], false);
            paint_stroke(window, &[p(7.5, 14.8), p(12.0, 19.0), p(16.5, 14.8)], false);
        }
        Icon::ChevronRight => {
            paint_stroke(window, &[p(9.0, 6.0), p(15.0, 12.0), p(9.0, 18.0)], false);
        }
        Icon::ChevronDown => {
            paint_stroke(window, &[p(6.0, 9.0), p(12.0, 15.0), p(18.0, 9.0)], false);
        }
        Icon::NodeVStack => {
            paint_rounded_rect_stroke(window, 3.5, 4.0, 20.5, 20.0, 2.6);
            paint_stroke(window, &[p(3.8, 12.0), p(20.2, 12.0)], false);
        }
        Icon::NodeHStack => {
            paint_rounded_rect_stroke(window, 3.5, 4.0, 20.5, 20.0, 2.6);
            paint_stroke(window, &[p(12.0, 4.3), p(12.0, 19.7)], false);
        }
        Icon::NodeBox => {
            paint_rounded_rect_stroke(window, 4.0, 4.0, 20.0, 20.0, 3.0);
        }
        Icon::NodeText => {
            paint_stroke(
                window,
                &[p(5.0, 7.6), p(5.0, 5.2), p(19.0, 5.2), p(19.0, 7.6)],
                false,
            );
            paint_stroke(window, &[p(12.0, 5.2), p(12.0, 19.0)], false);
            paint_stroke(window, &[p(8.5, 19.0), p(15.5, 19.0)], false);
        }
        Icon::NodeButton => {
            paint_rounded_rect_stroke(window, 3.0, 6.0, 21.0, 18.0, 6.0);
            paint_circle_fill(window, 12.0, 12.0, 1.6);
        }
        Icon::NodeTextField => {
            paint_stroke(
                window,
                &[p(12.8, 7.5), p(3.5, 7.5), p(3.5, 16.5), p(12.8, 16.5)],
                false,
            );
            paint_stroke(window, &[p(14.5, 4.5), p(20.5, 4.5)], false);
            paint_stroke(window, &[p(17.5, 4.5), p(17.5, 19.5)], false);
            paint_stroke(window, &[p(14.5, 19.5), p(20.5, 19.5)], false);
        }
        Icon::NodeIf => {
            paint_circle_stroke(window, 6.8, 6.5, 2.2);
            paint_circle_stroke(window, 6.8, 17.5, 2.2);
            paint_circle_stroke(window, 17.5, 12.0, 2.2);
            paint_stroke(window, &[p(6.8, 8.8), p(6.8, 15.2)], false);
            paint_stroke(window, &[p(9.0, 6.5), p(13.5, 12.0), p(15.2, 12.0)], false);
        }
        Icon::NodeFor => {
            for y in [6.5_f32, 12.0, 17.5] {
                paint_circle_fill(window, 4.5, y, 1.35);
                paint_stroke(window, &[p(9.0, y), p(20.5, y)], false);
            }
        }
        // Inspector category icons
        Icon::Palette => {
            let mut outline = arc_pts(12.0, 12.0, 8.4, 0.56 * PI, 1.90 * PI, 20);
            outline.push(p(19.6, 13.4));
            outline.push(p(16.6, 13.8));
            outline.push(p(14.5, 15.4));
            outline.push(p(14.8, 18.2));
            outline.push(p(13.2, 20.1));
            paint_stroke(window, &outline, true);
            paint_circle_fill(window, 8.2, 10.2, 1.2);
            paint_circle_fill(window, 11.8, 7.6, 1.2);
            paint_circle_fill(window, 15.8, 9.6, 1.2);
        }
        Icon::Spacing => {
            paint_rounded_rect_stroke(window, 8.0, 8.0, 16.0, 16.0, 1.8);
            paint_stroke(window, &[p(8.5, 4.0), p(15.5, 4.0)], false);
            paint_stroke(window, &[p(8.5, 20.0), p(15.5, 20.0)], false);
            paint_stroke(window, &[p(4.0, 8.5), p(4.0, 15.5)], false);
            paint_stroke(window, &[p(20.0, 8.5), p(20.0, 15.5)], false);
        }
        Icon::Dimensions => {
            paint_stroke(window, &[p(14.0, 4.5), p(19.5, 4.5), p(19.5, 10.0)], false);
            paint_stroke(window, &[p(10.0, 19.5), p(4.5, 19.5), p(4.5, 14.0)], false);
            paint_stroke(window, &[p(19.2, 4.8), p(13.8, 10.2)], false);
            paint_stroke(window, &[p(4.8, 19.2), p(10.2, 13.8)], false);
        }
        // Abstract `:icon/<name>` icons
        Icon::Copy => {
            paint_rounded_rect_stroke(window, 9.0, 9.0, 20.0, 20.0, 2.0);
            paint_stroke(
                window,
                &[
                    p(6.0, 15.0),
                    p(4.0, 15.0),
                    p(4.0, 4.0),
                    p(15.0, 4.0),
                    p(15.0, 6.0),
                ],
                false,
            );
        }
        Icon::Search => {
            paint_circle_stroke(window, 11.0, 11.0, 6.5);
            paint_stroke(window, &[p(16.0, 16.0), p(20.5, 20.5)], false);
        }
        Icon::Settings => {
            paint_circle_stroke(window, 12.0, 12.0, 3.2);
            paint_circle_stroke(window, 12.0, 12.0, 7.4);
            for i in 0..8 {
                let a = (i as f32 / 8.0) * TAU;
                paint_stroke(
                    window,
                    &[
                        p(12.0 + 7.4 * a.cos(), 12.0 + 7.4 * a.sin()),
                        p(12.0 + 9.6 * a.cos(), 12.0 + 9.6 * a.sin()),
                    ],
                    false,
                );
            }
        }
        Icon::ArrowLeft => {
            paint_stroke(window, &[p(19.0, 12.0), p(5.0, 12.0)], false);
            paint_stroke(window, &[p(11.0, 6.0), p(5.0, 12.0), p(11.0, 18.0)], false);
        }
        Icon::ArrowRight => {
            paint_stroke(window, &[p(5.0, 12.0), p(19.0, 12.0)], false);
            paint_stroke(window, &[p(13.0, 6.0), p(19.0, 12.0), p(13.0, 18.0)], false);
        }
        Icon::Refresh => {
            let (arc, head) = circular_arrow_geometry(true);
            let arc_px: Vec<Point<Pixels>> = arc.into_iter().map(|(x, y)| p(x, y)).collect();
            let head_px: Vec<Point<Pixels>> = head.into_iter().map(|(x, y)| p(x, y)).collect();
            paint_stroke(window, &arc_px, false);
            paint_stroke(window, &head_px, false);
        }
        Icon::RotateCcw => {
            let (arc, head) = circular_arrow_geometry(false);
            let arc_px: Vec<Point<Pixels>> = arc.into_iter().map(|(x, y)| p(x, y)).collect();
            let head_px: Vec<Point<Pixels>> = head.into_iter().map(|(x, y)| p(x, y)).collect();
            paint_stroke(window, &arc_px, false);
            paint_stroke(window, &head_px, false);
        }
        Icon::Share => {
            paint_stroke(window, &[p(12.0, 3.8), p(12.0, 15.0)], false);
            paint_stroke(window, &[p(8.0, 7.8), p(12.0, 3.8), p(16.0, 7.8)], false);
            paint_stroke(
                window,
                &[p(5.0, 12.5), p(5.0, 19.5), p(19.0, 19.5), p(19.0, 12.5)],
                false,
            );
        }
        Icon::Heart => {
            let mut pts = Vec::with_capacity(24);
            pts.push(p(12.0, 19.8));
            pts.push(p(5.0, 12.8));
            pts.extend(arc_pts(8.0, 8.8, 4.2, PI * 0.82, -PI * 0.08, 8));
            pts.extend(arc_pts(16.0, 8.8, 4.2, -PI * 0.92, PI * 0.18, 8));
            pts.push(p(19.0, 12.8));
            paint_stroke(window, &pts, true);
        }
        Icon::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let r = if i % 2 == 0 { 8.4 } else { 3.8 };
                let a = -PI * 0.5 + (i as f32 / 10.0) * TAU;
                pts.push(p(12.0 + r * a.cos(), 12.4 + r * a.sin()));
            }
            paint_stroke(window, &pts, true);
        }
        Icon::Info => {
            paint_circle_stroke(window, 12.0, 12.0, 8.2);
            paint_stroke(window, &[p(12.0, 11.2), p(12.0, 16.5)], false);
            paint_circle_fill(window, 12.0, 8.0, 1.0);
        }
        Icon::Play
        | Icon::Pause
        | Icon::Appearance
        | Icon::Devices
        | Icon::Smartphone
        | Icon::Tablet
        | Icon::Laptop
        | Icon::Monitor
        | Icon::Proportions
        | Icon::Maximize
        | Icon::RotateDevice => {}
    }
}

/// Computes normalized 24x24 stroke coordinates for a clockwise (`Refresh`) or
/// counter-clockwise (`RotateCcw`) circular arrow with the arrowhead vertex anchored
/// exactly on the arc endpoint.
fn circular_arrow_geometry(clockwise: bool) -> (Vec<(f32, f32)>, [(f32, f32); 3]) {
    let (cx, cy, r, arm) = (12.0_f32, 12.0_f32, 7.6_f32, 4.0_f32);
    let (a_start, a_end) = if clockwise {
        (0.14 * PI, 1.82 * PI)
    } else {
        (0.86 * PI, -0.82 * PI)
    };
    let segs = 20_usize;
    let arc: Vec<(f32, f32)> = (0..=segs)
        .map(|i| {
            let t = i as f32 / segs as f32;
            let a = a_start + (a_end - a_start) * t;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    let (tip_x, tip_y) = *arc.last().expect("circular arrow arc has endpoints");
    let head = if clockwise {
        [(tip_x, tip_y - arm), (tip_x, tip_y), (tip_x - arm, tip_y)]
    } else {
        [(tip_x, tip_y - arm), (tip_x, tip_y), (tip_x + arm, tip_y)]
    };
    (arc, head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_all_abstract_icon_names() {
        for name in LEGACY_ABSTRACT_ICON_NAMES {
            assert!(
                Icon::from_abstract_name(name).is_some(),
                "missing icon mapping for {name}"
            );
            assert!(
                Icon::from_abstract_name(&format!(":icon/{name}")).is_some(),
                "missing prefixed icon mapping for :icon/{name}"
            );
        }
    }

    #[test]
    fn maps_for_node_kind_to_list_icon() {
        assert_eq!(Icon::for_node_kind("for"), Icon::NodeFor);
        assert_eq!(Icon::for_node_kind("if"), Icon::NodeIf);
    }

    #[test]
    fn circular_arrow_head_anchors_on_arc_endpoint_within_viewbox() {
        for clockwise in [true, false] {
            let (arc, head) = circular_arrow_geometry(clockwise);
            let end = *arc.last().expect("arc endpoint");
            assert!((head[1].0 - end.0).abs() < 1e-4);
            assert!((head[1].1 - end.1).abs() < 1e-4);
            // Every vertex stays inside the 24x24 icon bounds with margin for stroke width.
            for (x, y) in arc.iter().chain(head.iter()) {
                assert!((2.0..=22.0).contains(x), "x out of bounds: {x}");
                assert!((2.0..=22.0).contains(y), "y out of bounds: {y}");
            }
            // Start and end leave an open gap (do not collide or overlap the arrowhead).
            let start = arc[0];
            let gap = (end.0 - start.0).hypot(end.1 - start.1);
            assert!(gap > 5.0, "expected clear open arc gap, got {gap}");
        }
    }
}
