use gpui::{Bounds, Pixels};

/// Pure axis-aligned rectangle used by popover placement calculations and tests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LayoutRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_gpui_bounds(bounds: Bounds<Pixels>, origin_x: f32, origin_y: f32) -> Self {
        Self {
            x: f32::from(bounds.origin.x) - origin_x,
            y: f32::from(bounds.origin.y) - origin_y,
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        }
    }

    pub fn min_x(self) -> f32 {
        self.x
    }

    pub fn max_x(self) -> f32 {
        self.x + self.width
    }

    pub fn mid_y(self) -> f32 {
        self.y + self.height * 0.5
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopoverPlacement {
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
    pub clamped_drag_x: f32,
    pub clamped_drag_y: f32,
}

/// Pure anchor-based popover placement algorithm matching `RefinelPopoverLayout.swift`.
pub struct RefinelPopoverLayout;

impl RefinelPopoverLayout {
    pub const DEFAULT_WIDTH: f32 = 336.0;
    pub const DEFAULT_MAX_HEIGHT: f32 = 540.0;
    pub const DEFAULT_SPACING: f32 = 12.0;
    pub const DEFAULT_MARGIN: f32 = 12.0;
    pub const TOP_SAFE_MARGIN: f32 = 54.0;

    pub fn popover_size(
        canvas_width: f32,
        canvas_height: f32,
        preferred_width: f32,
        max_height: f32,
        margin: f32,
        top_margin: Option<f32>,
    ) -> (f32, f32) {
        let effective_top = top_margin.unwrap_or(margin);
        let max_avail_w = (canvas_width - margin * 2.0).max(220.0);
        let width = preferred_width.min(max_avail_w);
        let max_avail_h = (canvas_height - effective_top - margin).max(180.0);
        let height = max_height.min(max_avail_h);
        (width, height)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn placement(
        anchor_frame: Option<LayoutRect>,
        canvas_width: f32,
        canvas_height: f32,
        popover_width: f32,
        popover_height: f32,
        drag_offset: (f32, f32),
        spacing: f32,
        margin: f32,
        top_margin: Option<f32>,
    ) -> PopoverPlacement {
        let effective_top = top_margin.unwrap_or(margin);
        let min_x = margin;
        let max_x = (canvas_width - popover_width - margin).max(min_x);
        let min_y = effective_top;
        let max_y = (canvas_height - popover_height - margin).max(min_y);

        let base_x = match anchor_frame {
            Some(frame) if frame.width > 0.0 => {
                let right_x = frame.max_x() + spacing;
                let left_x = frame.min_x() - popover_width - spacing;
                if right_x + popover_width <= canvas_width - margin {
                    right_x
                } else if left_x >= margin {
                    left_x
                } else {
                    let space_left = frame.min_x();
                    let space_right = canvas_width - frame.max_x();
                    if space_left > space_right {
                        min_x
                    } else {
                        max_x
                    }
                }
            }
            _ => max_x,
        };

        let base_y = match anchor_frame {
            Some(frame) if frame.height > 0.0 => {
                let centered_y = frame.mid_y() - popover_height * 0.5;
                centered_y.clamp(min_y, max_y)
            }
            _ => min_y,
        };

        let final_x = (base_x + drag_offset.0).clamp(min_x, max_x);
        let final_y = (base_y + drag_offset.1).clamp(min_y, max_y);

        PopoverPlacement {
            origin_x: final_x,
            origin_y: final_y,
            width: popover_width,
            height: popover_height,
            clamped_drag_x: final_x - base_x,
            clamped_drag_y: final_y - base_y,
        }
    }
}

/// Resolved inner horizontal widths for inset docked side panels inside a fixed-size window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InsetWorkspaceLayout {
    pub left_width: f32,
    pub canvas_width: f32,
    pub right_width: f32,
}

impl InsetWorkspaceLayout {
    /// Target minimum canvas width so the floating corner HUD and main preview stay unobstructed.
    pub const PREFERRED_MIN_CANVAS_WIDTH: f32 = 340.0;
    /// Minimum comfortable width per docked side panel before sharing further reduction with canvas.
    pub const MIN_COMFORTABLE_PANEL_WIDTH: f32 = 260.0;

    /// Computes exact `(left_width, canvas_width, right_width)` inside `total_width` without
    /// resizing the host window. Keeps full preferred panel widths whenever the canvas can retain
    /// `PREFERRED_MIN_CANVAS_WIDTH`; otherwise shrinks panels proportionally while keeping the
    /// sum strictly equal to `total_width`.
    pub fn compute(total_width: f32, left_preferred: f32, right_preferred: f32) -> Self {
        let total = if total_width.is_finite() {
            total_width.max(0.0)
        } else {
            0.0
        };
        let pref_l = if left_preferred.is_finite() {
            left_preferred.max(0.0)
        } else {
            0.0
        };
        let pref_r = if right_preferred.is_finite() {
            right_preferred.max(0.0)
        } else {
            0.0
        };
        let pref_sum = pref_l + pref_r;
        if pref_sum <= 0.0 || total <= 0.0 {
            return Self {
                left_width: 0.0,
                canvas_width: total,
                right_width: 0.0,
            };
        }

        let min_l = if pref_l > 0.0 {
            pref_l.min(Self::MIN_COMFORTABLE_PANEL_WIDTH)
        } else {
            0.0
        };
        let min_r = if pref_r > 0.0 {
            pref_r.min(Self::MIN_COMFORTABLE_PANEL_WIDTH)
        } else {
            0.0
        };
        let min_panel_sum = min_l + min_r;
        let min_canvas = Self::PREFERRED_MIN_CANVAS_WIDTH;

        let panel_budget = if total >= pref_sum + min_canvas {
            pref_sum
        } else if total >= min_panel_sum + min_canvas {
            total - min_canvas
        } else {
            total * (min_panel_sum / (min_panel_sum + min_canvas))
        };

        let (left_width, right_width) = if pref_l > 0.0 && pref_r > 0.0 {
            let l = (panel_budget * (pref_l / pref_sum))
                .round()
                .clamp(0.0, panel_budget);
            let r = (panel_budget - l).max(0.0);
            (l, r)
        } else if pref_l > 0.0 {
            (panel_budget.round().clamp(0.0, total), 0.0)
        } else {
            (0.0, panel_budget.round().clamp(0.0, total))
        };
        let canvas_width = (total - left_width - right_width).max(0.0);

        Self {
            left_width,
            canvas_width,
            right_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_right_flips_left_and_clamps() {
        let anchor = LayoutRect::new(60.0, 200.0, 120.0, 44.0);
        let right = RefinelPopoverLayout::placement(
            Some(anchor),
            800.0,
            640.0,
            310.0,
            400.0,
            (0.0, 0.0),
            RefinelPopoverLayout::DEFAULT_SPACING,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );
        assert_eq!(right.origin_x, 192.0);
        assert!((right.origin_y - 54.0).abs() < 1e-3);

        let anchor_r = LayoutRect::new(520.0, 260.0, 200.0, 44.0);
        let flipped = RefinelPopoverLayout::placement(
            Some(anchor_r),
            800.0,
            640.0,
            310.0,
            300.0,
            (0.0, 0.0),
            RefinelPopoverLayout::DEFAULT_SPACING,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );
        assert_eq!(flipped.origin_x, 198.0);
        assert_eq!(RefinelPopoverLayout::DEFAULT_WIDTH, 336.0);
    }

    #[test]
    fn inset_workspace_layout_keeps_exact_window_width_across_panel_combinations() {
        // No panels
        let none = InsetWorkspaceLayout::compute(920.0, 0.0, 0.0);
        assert_eq!(none.left_width, 0.0);
        assert_eq!(none.canvas_width, 920.0);
        assert_eq!(none.right_width, 0.0);

        // Single left AI panel inside default 920px window preserves full preferred 356px
        let left_only = InsetWorkspaceLayout::compute(920.0, 356.0, 0.0);
        assert_eq!(left_only.left_width, 356.0);
        assert_eq!(left_only.canvas_width, 564.0);
        assert_eq!(left_only.right_width, 0.0);

        // Single right Inspector panel inside default 920px window preserves full preferred 336px
        let right_only = InsetWorkspaceLayout::compute(920.0, 0.0, 336.0);
        assert_eq!(right_only.left_width, 0.0);
        assert_eq!(right_only.canvas_width, 584.0);
        assert_eq!(right_only.right_width, 336.0);

        // Both panels inside default 920px window share space while keeping 340px canvas for HUD
        let both_default = InsetWorkspaceLayout::compute(920.0, 356.0, 336.0);
        assert_eq!(
            both_default.left_width + both_default.canvas_width + both_default.right_width,
            920.0
        );
        assert_eq!(both_default.canvas_width, 340.0);
        assert_eq!(both_default.left_width, 298.0);
        assert_eq!(both_default.right_width, 282.0);

        // Wide window keeps full preferred widths for both panels
        let both_wide = InsetWorkspaceLayout::compute(1280.0, 356.0, 336.0);
        assert_eq!(both_wide.left_width, 356.0);
        assert_eq!(both_wide.right_width, 336.0);
        assert_eq!(both_wide.canvas_width, 588.0);

        // Narrow window never overflows total width
        for total in [360.0_f32, 500.0, 640.0, 800.0, 920.0, 1200.0] {
            for (l, r) in [(356.0, 0.0), (0.0, 336.0), (356.0, 336.0)] {
                let res = InsetWorkspaceLayout::compute(total, l, r);
                assert!(
                    (res.left_width + res.canvas_width + res.right_width - total).abs() < 1e-3,
                    "sum mismatch for total={total}, l={l}, r={r}: {res:?}"
                );
                assert!(res.left_width >= 0.0 && res.canvas_width >= 0.0 && res.right_width >= 0.0);
            }
        }
    }
}
