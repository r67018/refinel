use eframe::egui::{self, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, pos2};
use eframe::epaint::PathShape;
use std::f32::consts::{PI, TAU};

/// Lucide-style 24x24 normalized vector icons painted directly via `egui::Painter`.
/// Zero bundled Apple/SF icon assets; 100% crisp geometric primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Pointer,
    Edit,
    Undo,
    Redo,
    Sun,
    Moon,
    AutoTheme,
    SidebarRight,
    FloatPanel,
    CloseX,
    Sparkles,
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
    NodeVStack,
    NodeHStack,
    NodeBox,
    NodeText,
    NodeButton,
    NodeTextField,
    NodeIf,
}

impl Icon {
    pub fn for_node_kind(kind: &str) -> Self {
        match kind {
            "vstack" => Self::NodeVStack,
            "hstack" => Self::NodeHStack,
            "box" => Self::NodeBox,
            "text" => Self::NodeText,
            "button" => Self::NodeButton,
            "text-field" => Self::NodeTextField,
            "if" => Self::NodeIf,
            _ => Self::NodeBox,
        }
    }
}

/// Paints a crisp, proportional Lucide 24x24 vector icon centered in `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.width().min(rect.height()).max(6.0);
    // Clean Lucide 1.5-1.75px normalized stroke weight (scales proportionally without turning blobby at 11pt).
    let stroke_w = (size * 0.095).clamp(1.15, 1.75);
    let stroke = Stroke::new(stroke_w, color);

    // Map normalized [0..24] Lucide viewBox coordinates into a square centered in `rect`.
    let origin = pos2(rect.center().x - size * 0.5, rect.center().y - size * 0.5);
    let p = |x: f32, y: f32| -> Pos2 {
        pos2(origin.x + (x / 24.0) * size, origin.y + (y / 24.0) * size)
    };
    let s = |v: f32| -> f32 { (v / 24.0) * size };
    let cr = |v: f32| -> CornerRadius {
        CornerRadius::same(s(v).round().clamp(1.0, 12.0) as u8)
    };

    let cap_r = stroke_w * 0.44;
    let line = |a: Pos2, b: Pos2| {
        painter.line_segment([a, b], stroke);
        painter.circle_filled(a, cap_r, color);
        painter.circle_filled(b, cap_r, color);
    };

    let open_path = |pts: Vec<Pos2>| {
        if pts.len() < 2 {
            return;
        }
        let first = pts[0];
        let last = *pts.last().unwrap_or(&first);
        painter.add(Shape::Path(PathShape::line(pts, stroke)));
        painter.circle_filled(first, cap_r, color);
        painter.circle_filled(last, cap_r, color);
    };

    let closed_path = |pts: Vec<Pos2>| {
        if pts.len() < 3 {
            return;
        }
        painter.add(Shape::Path(PathShape::closed_line(pts, stroke)));
    };

    let arc_pts = |cx: f32, cy: f32, r: f32, start_rad: f32, end_rad: f32, segs: usize| -> Vec<Pos2> {
        (0..=segs)
            .map(|i| {
                let t = i as f32 / segs as f32;
                let a = start_rad + (end_rad - start_rad) * t;
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };

    match icon {
        Icon::Pointer => {
            closed_path(vec![
                p(5.5, 3.5),
                p(5.5, 19.2),
                p(9.8, 15.2),
                p(12.6, 20.5),
                p(15.0, 19.3),
                p(12.2, 14.0),
                p(18.0, 13.8),
            ]);
        }
        Icon::Edit => {
            closed_path(vec![
                p(16.8, 4.0),
                p(20.0, 7.2),
                p(8.4, 18.8),
                p(4.2, 19.8),
                p(5.2, 15.6),
            ]);
            line(p(14.2, 6.6), p(17.4, 9.8));
        }
        Icon::Undo => {
            open_path(vec![p(9.0, 13.5), p(4.5, 9.0), p(9.0, 4.5)]);
            let mut curve = vec![p(4.8, 9.0), p(14.8, 9.0)];
            curve.extend(arc_pts(14.8, 14.0, 5.0, -PI * 0.5, PI * 0.5, 12));
            curve.push(p(11.0, 19.0));
            open_path(curve);
        }
        Icon::Redo => {
            open_path(vec![p(15.0, 13.5), p(19.5, 9.0), p(15.0, 4.5)]);
            let mut curve = vec![p(19.2, 9.0), p(9.2, 9.0)];
            curve.extend(arc_pts(9.2, 14.0, 5.0, -PI * 0.5, -PI * 1.5, 12));
            curve.push(p(13.0, 19.0));
            open_path(curve);
        }
        Icon::Sun => {
            painter.circle_stroke(p(12.0, 12.0), s(4.2), stroke);
            for i in 0..8 {
                let angle = (i as f32 / 8.0) * TAU;
                let a = p(12.0 + 7.4 * angle.cos(), 12.0 + 7.4 * angle.sin());
                let b = p(12.0 + 9.8 * angle.cos(), 12.0 + 9.8 * angle.sin());
                line(a, b);
            }
        }
        Icon::Moon => {
            // Exact geometric crescent from two intersecting circles (zero kinks or self-intersection).
            let (c1x, c1y, r1) = (12.4_f32, 12.4_f32, 8.0_f32);
            let (c2x, c2y, r2) = (16.4_f32, 8.4_f32, 6.2_f32);
            let dx = c2x - c1x;
            let dy = c2y - c1y;
            let d = dx.hypot(dy);
            let dir = dy.atan2(dx);
            let cos_a = ((r1 * r1 + d * d - r2 * r2) / (2.0 * r1 * d)).clamp(-1.0, 1.0);
            let alpha = cos_a.acos();

            // Outer crescent arc (clockwise around bottom-left in screen coords)
            let a_start = dir + alpha;
            let a_end = dir - alpha + TAU;
            let mut pts = arc_pts(c1x, c1y, r1, a_start, a_end, 18);

            // Inner cutout arc connecting top tip back to right tip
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
            closed_path(pts);
        }
        Icon::AutoTheme => {
            painter.circle_stroke(p(12.0, 12.0), s(8.2), stroke);
            // Convex right semicircle without duplicate endpoints.
            let half = arc_pts(12.0, 12.0, 8.2, -PI * 0.5, PI * 0.5, 18);
            painter.add(Shape::convex_polygon(half, color, Stroke::NONE));
        }
        Icon::SidebarRight => {
            let r = Rect::from_min_max(p(3.0, 4.5), p(21.0, 19.5));
            painter.rect_stroke(r, cr(2.6), stroke, egui::StrokeKind::Middle);
            line(p(14.5, 4.8), p(14.5, 19.2));
            line(p(17.0, 8.8), p(18.8, 8.8));
            line(p(17.0, 12.2), p(18.8, 12.2));
        }
        Icon::FloatPanel => {
            // Back window frame cleanly tucked behind the floating front popover
            open_path(vec![
                p(8.5, 14.5),
                p(4.0, 14.5),
                p(4.0, 4.5),
                p(16.0, 4.5),
                p(16.0, 9.0),
            ]);
            let front = Rect::from_min_max(p(8.5, 9.0), p(20.5, 19.5));
            painter.rect_stroke(front, cr(2.2), stroke, egui::StrokeKind::Middle);
        }
        Icon::CloseX => {
            line(p(6.5, 6.5), p(17.5, 17.5));
            line(p(17.5, 6.5), p(6.5, 17.5));
        }
        Icon::Sparkles => {
            // Smooth 4-point diamond star using quadratic Bezier interpolation toward center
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
            closed_path(star);
            // Tiny secondary sparkle
            line(p(19.0, 3.5), p(19.0, 7.5));
            line(p(17.0, 5.5), p(21.0, 5.5));
        }
        Icon::Check => {
            open_path(vec![p(5.0, 12.5), p(10.0, 17.5), p(19.2, 6.8)]);
        }
        Icon::Plus => {
            line(p(12.0, 5.5), p(12.0, 18.5));
            line(p(5.5, 12.0), p(18.5, 12.0));
        }
        Icon::Trash => {
            line(p(4.5, 6.8), p(19.5, 6.8));
            open_path(vec![p(9.0, 6.8), p(9.5, 4.2), p(14.5, 4.2), p(15.0, 6.8)]);
            open_path(vec![p(6.8, 6.8), p(7.6, 19.5), p(16.4, 19.5), p(17.2, 6.8)]);
            line(p(10.2, 10.6), p(10.4, 16.0));
            line(p(13.8, 10.6), p(13.6, 16.0));
        }
        Icon::Columns => {
            let r = Rect::from_min_max(p(3.5, 4.5), p(20.5, 19.5));
            painter.rect_stroke(r, cr(2.6), stroke, egui::StrokeKind::Middle);
            line(p(12.0, 4.8), p(12.0, 19.2));
        }
        Icon::OsCube => {
            // Crisp isometric cube (Lucide `box` matching SwiftUI's cube icon)
            closed_path(vec![
                p(12.0, 3.0),
                p(20.0, 7.5),
                p(20.0, 16.5),
                p(12.0, 21.0),
                p(4.0, 16.5),
                p(4.0, 7.5),
            ]);
            open_path(vec![p(4.2, 7.6), p(12.0, 12.0), p(19.8, 7.6)]);
            line(p(12.0, 12.0), p(12.0, 20.8));
        }
        Icon::MockFlask => {
            line(p(9.0, 3.8), p(15.0, 3.8));
            open_path(vec![
                p(10.0, 3.8),
                p(10.0, 9.6),
                p(5.0, 18.6),
                p(6.0, 20.0),
                p(18.0, 20.0),
                p(19.0, 18.6),
                p(14.0, 9.6),
                p(14.0, 3.8),
            ]);
            line(p(7.4, 15.2), p(16.6, 15.2));
        }
        Icon::CodeAction => {
            // Crisp Lucide `terminal` chevron-code `>_` icon
            open_path(vec![p(4.5, 7.0), p(10.5, 12.0), p(4.5, 17.0)]);
            line(p(12.5, 17.0), p(19.5, 17.0));
        }
        Icon::Wifi => {
            open_path(arc_pts(12.0, 18.0, 11.0, -PI * 0.78, -PI * 0.22, 12));
            open_path(arc_pts(12.0, 18.0, 7.2, -PI * 0.76, -PI * 0.24, 10));
            open_path(arc_pts(12.0, 18.0, 3.6, -PI * 0.74, -PI * 0.26, 8));
            painter.circle_filled(p(12.0, 18.5), s(1.35), color);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(p(5.0, 11.0), p(19.0, 20.0));
            painter.rect_stroke(body, cr(2.2), stroke, egui::StrokeKind::Middle);
            // Upward arch in screen coordinates (+Y down => PI to TAU passes through 1.5*PI = UP).
            let mut shackle = vec![p(8.0, 11.0)];
            shackle.extend(arc_pts(12.0, 8.2, 4.0, PI, TAU, 14));
            shackle.push(p(16.0, 11.0));
            open_path(shackle);
        }
        Icon::ChevronUpDown => {
            open_path(vec![p(7.5, 9.2), p(12.0, 5.0), p(16.5, 9.2)]);
            open_path(vec![p(7.5, 14.8), p(12.0, 19.0), p(16.5, 14.8)]);
        }
        Icon::NodeVStack => {
            // Crisp stacked container icon matching SwiftUI's rectangle stack
            let outer = Rect::from_min_max(p(3.5, 4.0), p(20.5, 20.0));
            painter.rect_stroke(outer, cr(2.6), stroke, egui::StrokeKind::Middle);
            line(p(3.8, 12.0), p(20.2, 12.0));
        }
        Icon::NodeHStack => {
            // Crisp side-by-side columns container icon
            let outer = Rect::from_min_max(p(3.5, 4.0), p(20.5, 20.0));
            painter.rect_stroke(outer, cr(2.6), stroke, egui::StrokeKind::Middle);
            line(p(12.0, 4.3), p(12.0, 19.7));
        }
        Icon::NodeBox => {
            let r = Rect::from_min_max(p(4.0, 4.0), p(20.0, 20.0));
            painter.rect_stroke(r, cr(3.0), stroke, egui::StrokeKind::Middle);
        }
        Icon::NodeText => {
            // Crisp serif-accented `T` glyph
            open_path(vec![p(5.0, 7.6), p(5.0, 5.2), p(19.0, 5.2), p(19.0, 7.6)]);
            line(p(12.0, 5.2), p(12.0, 19.0));
            line(p(8.5, 19.0), p(15.5, 19.0));
        }
        Icon::NodeButton => {
            // Clean rounded capsule button with crisp centered tap indicator dot
            let r = Rect::from_min_max(p(3.0, 6.0), p(21.0, 18.0));
            let rad = ((r.height() * 0.5).round() as u8).max(3);
            painter.rect_stroke(r, CornerRadius::same(rad), stroke, egui::StrokeKind::Middle);
            painter.circle_filled(p(12.0, 12.0), s(1.6).max(1.2), color);
        }
        Icon::NodeTextField => {
            // Clean minimal input frame on left + crisp tall I-beam cursor on right
            open_path(vec![
                p(12.8, 7.5),
                p(3.5, 7.5),
                p(3.5, 16.5),
                p(12.8, 16.5),
            ]);
            line(p(14.5, 4.5), p(20.5, 4.5));
            line(p(17.5, 4.5), p(17.5, 19.5));
            line(p(14.5, 19.5), p(20.5, 19.5));
        }
        Icon::NodeIf => {
            painter.circle_stroke(p(6.8, 6.5), s(2.2), stroke);
            painter.circle_stroke(p(6.8, 17.5), s(2.2), stroke);
            painter.circle_stroke(p(17.5, 12.0), s(2.2), stroke);
            line(p(6.8, 8.8), p(6.8, 15.2));
            open_path(vec![p(9.0, 6.5), p(13.5, 12.0), p(15.2, 12.0)]);
        }
    }
}
