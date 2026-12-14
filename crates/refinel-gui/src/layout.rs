use eframe::egui;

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

    pub fn from_egui_rect(rect: egui::Rect, canvas_origin: egui::Pos2) -> Self {
        Self {
            x: rect.min.x - canvas_origin.x,
            y: rect.min.y - canvas_origin.y,
            width: rect.width(),
            height: rect.height(),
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

impl PopoverPlacement {
    pub fn to_egui_rect(self, canvas_origin: egui::Pos2) -> egui::Rect {
        let min = egui::pos2(canvas_origin.x + self.origin_x, canvas_origin.y + self.origin_y);
        egui::Rect::from_min_size(min, egui::vec2(self.width, self.height))
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_popover_to_the_right_when_space_allows() {
        let anchor = LayoutRect::new(60.0, 200.0, 120.0, 44.0);
        let placed = RefinelPopoverLayout::placement(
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
        assert_eq!(placed.origin_x, 192.0);
        assert!((placed.origin_y - 54.0).abs() < 1e-3);
        assert_eq!(placed.clamped_drag_x, 0.0);
    }

    #[test]
    fn flips_popover_to_the_left_when_right_overflows() {
        let anchor = LayoutRect::new(520.0, 260.0, 200.0, 44.0);
        let placed = RefinelPopoverLayout::placement(
            Some(anchor),
            800.0,
            640.0,
            310.0,
            300.0,
            (0.0, 0.0),
            RefinelPopoverLayout::DEFAULT_SPACING,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );
        // 520 - 310 - 12 = 198
        assert_eq!(placed.origin_x, 198.0);
        assert!((placed.origin_y - 132.0).abs() < 1e-3);
    }

    #[test]
    fn clamps_to_canvas_bounds_and_drag_offset() {
        let anchor = LayoutRect::new(100.0, 200.0, 260.0, 44.0);
        let placed = RefinelPopoverLayout::placement(
            Some(anchor),
            480.0,
            600.0,
            310.0,
            420.0,
            (500.0, -400.0),
            RefinelPopoverLayout::DEFAULT_SPACING,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );
        // Canvas width 480, popover 310, margin 12 => max_x = 158
        assert_eq!(placed.origin_x, 158.0);
        assert_eq!(placed.origin_y, 54.0);
        assert_eq!(placed.origin_x - placed.clamped_drag_x, 158.0);
    }

    #[test]
    fn default_popover_width_is_336pt() {
        assert_eq!(RefinelPopoverLayout::DEFAULT_WIDTH, 336.0);
    }
}
