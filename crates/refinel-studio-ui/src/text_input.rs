use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    FontWeight, GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, ShapedLine,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
    actions, div, fill, point, prelude::*, px, relative, size,
};
use std::collections::VecDeque;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const CARET_WIDTH: f32 = 1.75;
const CARET_TRAILING_MARGIN: f32 = 3.0;

actions!(
    studio_text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        Enter,
        InsertNewline,
        Paste,
        Cut,
        Copy,
        ShowCharacterPalette,
    ]
);

pub fn bind_text_input_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("StudioTextInput")),
        KeyBinding::new("delete", Delete, Some("StudioTextInput")),
        KeyBinding::new("left", Left, Some("StudioTextInput")),
        KeyBinding::new("right", Right, Some("StudioTextInput")),
        KeyBinding::new("up", Up, Some("StudioTextInput")),
        KeyBinding::new("down", Down, Some("StudioTextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("StudioTextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("StudioTextInput")),
        KeyBinding::new("shift-up", SelectUp, Some("StudioTextInput")),
        KeyBinding::new("shift-down", SelectDown, Some("StudioTextInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("StudioTextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("StudioTextInput")),
        KeyBinding::new("cmd-v", Paste, Some("StudioTextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("StudioTextInput")),
        KeyBinding::new("cmd-c", Copy, Some("StudioTextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("StudioTextInput")),
        KeyBinding::new("cmd-x", Cut, Some("StudioTextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("StudioTextInput")),
        KeyBinding::new("home", Home, Some("StudioTextInput")),
        KeyBinding::new("end", End, Some("StudioTextInput")),
        KeyBinding::new("enter", Enter, Some("StudioTextInput")),
        KeyBinding::new("shift-enter", InsertNewline, Some("StudioTextInput")),
        KeyBinding::new(
            "ctrl-cmd-space",
            ShowCharacterPalette,
            Some("StudioTextInput"),
        ),
    ]);
}

#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Changed(String),
    Submitted(String),
    Blurred(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextHorizontalAlign {
    #[default]
    Leading,
    Center,
    Trailing,
}

#[derive(Debug, Clone)]
pub struct TextInputStyle {
    pub font_family: SharedString,
    pub font_weight: FontWeight,
    pub font_size: f32,
    pub italic: bool,
    pub tabular_nums: bool,
    pub text_color: Hsla,
    pub placeholder_color: Hsla,
    pub selection_bg: Hsla,
    pub caret_color: Hsla,
    pub bg_color: Option<Hsla>,
    pub radius: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub pad_top: Option<f32>,
    pub pad_right: Option<f32>,
    pub pad_bottom: Option<f32>,
    pub pad_left: Option<f32>,
    pub align: TextHorizontalAlign,
    pub masked: bool,
    pub multiline: bool,
    pub enter_inserts_newline: bool,
    pub max_lines: usize,
    pub max_length: Option<usize>,
    pub line_height: Option<f32>,
    pub intrinsic_content_width: Option<f32>,
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self {
            font_family: crate::fonts::ui_font_family(),
            font_weight: FontWeight::NORMAL,
            font_size: 12.5,
            italic: false,
            tabular_nums: false,
            text_color: gpui::white(),
            placeholder_color: gpui::white().opacity(0.38),
            selection_bg: gpui::hsla(0.58, 0.9, 0.55, 0.30),
            caret_color: gpui::hsla(0.58, 0.95, 0.55, 1.0),
            bg_color: None,
            radius: 8.0,
            pad_x: 9.0,
            pad_y: 5.0,
            pad_top: None,
            pad_right: None,
            pad_bottom: None,
            pad_left: None,
            align: TextHorizontalAlign::Leading,
            masked: false,
            multiline: false,
            enter_inserts_newline: false,
            max_lines: 1,
            max_length: None,
            line_height: None,
            intrinsic_content_width: None,
        }
    }
}

/// Optional per-byte-range rich text styling used during inline canvas text editing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RichSpanStyle {
    pub bold: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub color: Option<Hsla>,
    pub bg: Option<Hsla>,
}

/// Borderless, IME-capable GPUI text input supporting both single-line horizontal auto-scroll
/// (text fields) and multi-line soft-wrapping with vertical scrolling (text areas).
pub struct StudioTextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    rich_spans: Vec<(Range<usize>, RichSpanStyle)>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_wrapped_lines: Vec<WrappedLine>,
    last_line_height: Pixels,
    last_viewport_bounds: Option<Bounds<Pixels>>,
    scroll_x: f32,
    scroll_y: f32,
    last_max_scroll_x: f32,
    last_max_scroll_y: f32,
    scroll_follow_caret: bool,
    preferred_x: Option<Pixels>,
    is_selecting: bool,
    style: TextInputStyle,
    pending_echoes: VecDeque<String>,
    last_external: String,
    was_focused: bool,
}

impl EventEmitter<TextInputEvent> for StudioTextInput {}

impl StudioTextInput {
    pub fn new(
        cx: &mut Context<Self>,
        initial: impl Into<String>,
        placeholder: impl Into<String>,
        style: TextInputStyle,
    ) -> Self {
        let init_str: String = initial.into();
        let len = init_str.len();
        let line_h = px(line_height_px(&style));
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::from(init_str.clone()),
            placeholder: SharedString::from(placeholder.into()),
            selected_range: len..len,
            selection_reversed: false,
            marked_range: None,
            rich_spans: Vec::new(),
            last_layout: None,
            last_bounds: None,
            last_wrapped_lines: Vec::new(),
            last_line_height: line_h,
            last_viewport_bounds: None,
            scroll_x: 0.0,
            scroll_y: 0.0,
            last_max_scroll_x: 0.0,
            last_max_scroll_y: 0.0,
            scroll_follow_caret: false,
            preferred_x: None,
            is_selecting: false,
            style,
            pending_echoes: VecDeque::new(),
            last_external: init_str,
            was_focused: false,
        }
    }

    pub fn text(&self) -> &str {
        self.content.as_ref()
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    pub fn set_rich_spans(
        &mut self,
        spans: Vec<(Range<usize>, RichSpanStyle)>,
        cx: &mut Context<Self>,
    ) {
        self.rich_spans = spans;
        cx.notify();
    }

    pub fn set_text(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        let s: String = next.into();
        self.content = SharedString::from(s.clone());
        self.last_external = s;
        self.pending_echoes.clear();
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.preferred_x = None;
        if self.content.is_empty() {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.scroll_follow_caret = false;
        } else {
            self.scroll_follow_caret = true;
        }
        cx.notify();
    }

    /// Selects the entire content so typing immediately replaces the current text.
    pub fn select_all_content(&mut self, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_follow_caret = true;
        cx.notify();
    }

    /// Programmatically simulates user-entered text (preserving `last_external` so live
    /// `sync_external` reconciliation matches interactive typing and emits `Changed`).
    pub fn set_user_text(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        let raw: String = next.into();
        let mut sanitized = sanitize_inserted_text(&raw, self.style.multiline, true);
        if let Some(max_len) = self.style.max_length {
            sanitized = truncate_unicode_scalars(&sanitized, max_len);
        }
        let changed = self.content.as_ref() != sanitized.as_str();
        self.content = SharedString::from(sanitized);
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.preferred_x = None;
        if self.content.is_empty() {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.scroll_follow_caret = false;
        } else {
            self.scroll_follow_caret = true;
        }
        if changed {
            self.emit_change(cx);
        } else {
            cx.notify();
        }
    }

    /// Echo-reconciling sync from external runtime state (never stutters during fast typing!).
    pub fn sync_external(
        &mut self,
        external: &str,
        placeholder: &str,
        style: TextInputStyle,
        is_focused: bool,
    ) {
        if self.style.multiline != style.multiline {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.preferred_x = None;
        }
        self.style = style;
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = SharedString::from(placeholder.to_string());
        }
        if self.last_external != external {
            self.reconcile_external_value(external, is_focused);
        } else if !is_focused && self.content.as_ref() != external && self.pending_echoes.is_empty()
        {
            self.content = SharedString::from(external.to_string());
            let len = self.content.len();
            self.selected_range = len..len;
            self.preferred_x = None;
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.scroll_follow_caret = false;
        }
    }

    /// Reconciles an individual external state update in delivery order so rapid
    /// `SetState` -> `InvokeAction` cycles (e.g. typing then pressing Enter to clear)
    /// within the same frame never skip the intermediate echo and drop the reset.
    pub fn apply_external_value(
        &mut self,
        external: &str,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) {
        if self.reconcile_external_value(external, is_focused) {
            cx.notify();
        }
    }

    fn reconcile_external_value(&mut self, external: &str, is_focused: bool) -> bool {
        if reconcile_echo_and_value(
            &mut self.content,
            &mut self.last_external,
            &mut self.pending_echoes,
            external,
        ) {
            let len = self.content.len();
            self.selected_range = len..len;
            self.selection_reversed = false;
            self.marked_range = None;
            self.preferred_x = None;
            if is_focused && !self.content.is_empty() {
                self.scroll_follow_caret = true;
            } else {
                self.scroll_x = 0.0;
                self.scroll_y = 0.0;
                self.scroll_follow_caret = false;
            }
            true
        } else {
            false
        }
    }

    pub fn update_style_and_placeholder(&mut self, placeholder: &str, style: TextInputStyle) {
        if self.style.multiline != style.multiline {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.preferred_x = None;
        }
        self.style = style;
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = SharedString::from(placeholder.to_string());
        }
    }

    fn emit_change(&mut self, cx: &mut Context<Self>) {
        let val = self.content.to_string();
        self.pending_echoes.push_back(val.clone());
        while self.pending_echoes.len() > 32 {
            self.pending_echoes.pop_front();
        }
        cx.emit(TextInputEvent::Changed(val));
        cx.notify();
    }

    fn left(&mut self, _: &Left, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn up(&mut self, _: &Up, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.style.multiline {
            self.preferred_x = None;
            self.move_to(0, cx);
            return;
        }
        let target = self.vertical_move_offset(-1);
        self.move_to_keeping_preferred_x(target, cx);
    }

    fn down(&mut self, _: &Down, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.style.multiline {
            self.preferred_x = None;
            self.move_to(self.content.len(), cx);
            return;
        }
        let target = self.vertical_move_offset(1);
        self.move_to_keeping_preferred_x(target, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_up(&mut self, _: &SelectUp, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.style.multiline {
            self.preferred_x = None;
            self.select_to(0, cx);
            return;
        }
        let target = self.vertical_move_offset(-1);
        self.select_to_keeping_preferred_x(target, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.style.multiline {
            self.preferred_x = None;
            self.select_to(self.content.len(), cx);
            return;
        }
        let target = self.vertical_move_offset(1);
        self.select_to_keeping_preferred_x(target, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.move_to(self.content.len(), cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            return;
        }
        if self.style.multiline && self.style.enter_inserts_newline {
            self.replace_text_in_range(None, "\n", window, cx);
            return;
        }
        cx.emit(TextInputEvent::Submitted(self.content.to_string()));
        cx.notify();
    }

    fn insert_newline(&mut self, _: &InsertNewline, window: &mut Window, cx: &mut Context<Self>) {
        if self.style.multiline {
            self.replace_text_in_range(None, "\n", window, cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.preferred_x = None;
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let sanitized = sanitize_inserted_text(&text, self.style.multiline, true);
            self.replace_text_in_range(None, &sanitized, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        self.preferred_x = None;
        window.focus(&self.focus_handle);
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx);
        }
        cx.stop_propagation();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.preferred_x = None;
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line_h = px(line_height_px(&self.style));
        let delta = event.delta.pixel_delta(line_h);

        if self.style.multiline {
            if self.last_max_scroll_y <= 0.0 {
                return;
            }
            let dy = f32::from(delta.y);
            if dy.abs() <= 0.01 {
                return;
            }
            let next = (self.scroll_y - dy).clamp(0.0, self.last_max_scroll_y);
            if (next - self.scroll_y).abs() > 0.01 {
                self.scroll_y = next;
                self.scroll_follow_caret = false;
                cx.stop_propagation();
                cx.notify();
            }
        } else {
            if self.last_max_scroll_x <= 0.0 {
                return;
            }
            let dx = if f32::from(delta.x).abs() > 0.01 {
                f32::from(delta.x)
            } else if event.modifiers.shift && f32::from(delta.y).abs() > 0.01 {
                f32::from(delta.y)
            } else {
                0.0
            };
            if dx.abs() <= 0.01 {
                return;
            }
            let next = (self.scroll_x - dx).clamp(0.0, self.last_max_scroll_x);
            if (next - self.scroll_x).abs() > 0.01 {
                self.scroll_x = next;
                self.scroll_follow_caret = false;
                cx.stop_propagation();
                cx.notify();
            }
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.move_to_keeping_preferred_x(offset, cx);
    }

    fn move_to_keeping_preferred_x(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = offset.min(self.content.len());
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.scroll_follow_caret = true;
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
        .min(self.content.len())
    }

    fn vertical_move_offset(&mut self, delta_lines: i32) -> usize {
        if self.content.is_empty() || self.last_wrapped_lines.is_empty() {
            return if delta_lines < 0 {
                0
            } else {
                self.content.len()
            };
        }
        let line_h = self.last_line_height;
        let disp_cursor =
            content_to_display_offset(&self.content, self.style.masked, self.cursor_offset());
        let caret_pos = wrapped_caret_position(&self.last_wrapped_lines, disp_cursor, line_h);
        let target_x = *self.preferred_x.get_or_insert(caret_pos.x);
        let total_h: Pixels = self
            .last_wrapped_lines
            .iter()
            .fold(px(0.0), |acc, l| acc + l.size(line_h).height);

        let probe_y = if delta_lines < 0 {
            if caret_pos.y < line_h * 0.5 {
                return 0;
            }
            caret_pos.y - line_h * 0.5
        } else {
            if caret_pos.y + line_h * 1.5 > total_h {
                return self.content.len();
            }
            caret_pos.y + line_h * 1.5
        };

        let disp_idx = wrapped_index_for_content_point(
            &self.last_wrapped_lines,
            point(target_x, probe_y),
            line_h,
        );
        display_to_content_offset(&self.content, self.style.masked, disp_idx)
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        if self.style.multiline {
            let Some(viewport) = self.last_viewport_bounds.as_ref() else {
                return self.content.len();
            };
            if self.last_wrapped_lines.is_empty() {
                return self.content.len();
            }
            let content_y = position.y - viewport.top() + px(self.scroll_y);
            let content_x = (position.x - viewport.left()).max(px(0.0));
            if content_y < px(0.0) {
                return 0;
            }
            let disp_idx = wrapped_index_for_content_point(
                &self.last_wrapped_lines,
                point(content_x, content_y),
                self.last_line_height,
            );
            return display_to_content_offset(&self.content, self.style.masked, disp_idx);
        }

        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.content.len();
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let disp_idx = line.closest_index_for_x(position.x - bounds.left());
        display_to_content_offset(&self.content, self.style.masked, disp_idx)
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.preferred_x = None;
        self.select_to_keeping_preferred_x(offset, cx);
    }

    fn select_to_keeping_preferred_x(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.scroll_follow_caret = true;
        cx.notify();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for StudioTextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());

        let sanitized = sanitize_inserted_text(new_text, self.style.multiline, false);
        let (updated, new_pos) = replace_text_with_max_length(
            self.content.as_ref(),
            start,
            end,
            &sanitized,
            self.style.max_length,
        );
        let had_marked = self.marked_range.is_some();
        let changed = updated != self.content.as_ref();
        self.content = SharedString::from(updated);
        self.selected_range = new_pos..new_pos;
        self.selection_reversed = false;
        self.marked_range = None;
        self.preferred_x = None;
        self.scroll_follow_caret = true;
        if changed || had_marked {
            self.emit_change(cx);
        } else {
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());

        let sanitized = sanitize_inserted_text(new_text, self.style.multiline, false);
        let updated = format!(
            "{}{}{}",
            &self.content[..start],
            sanitized,
            &self.content[end..]
        );
        self.content = SharedString::from(updated);
        if !sanitized.is_empty() {
            self.marked_range = Some(start..start + sanitized.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|nr| {
                (nr.start + start).min(self.content.len())..(nr.end + start).min(self.content.len())
            })
            .unwrap_or_else(|| start + sanitized.len()..start + sanitized.len());
        self.preferred_x = None;
        self.scroll_follow_caret = true;
        self.emit_change(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let masked = self.style.masked && !self.content.is_empty();
        let disp_start = content_to_display_offset(&self.content, masked, range.start);
        let disp_end = content_to_display_offset(&self.content, masked, range.end);

        if self.style.multiline {
            if self.last_wrapped_lines.is_empty() {
                return Some(Bounds::new(
                    bounds.origin,
                    size(px(CARET_WIDTH), self.last_line_height),
                ));
            }
            let viewport = self.last_viewport_bounds.unwrap_or(bounds);
            let line_h = self.last_line_height;
            let p0 = wrapped_caret_position(&self.last_wrapped_lines, disp_start, line_h);
            let p1 = wrapped_caret_position(&self.last_wrapped_lines, disp_end, line_h);
            let y0 = (viewport.top() + p0.y - px(self.scroll_y)).clamp(
                viewport.top(),
                (viewport.bottom() - line_h).max(viewport.top()),
            );
            let x0 = (viewport.left() + p0.x).clamp(viewport.left(), viewport.right());
            let x1 = if p1.y == p0.y {
                (viewport.left() + p1.x).clamp(x0, viewport.right())
            } else {
                viewport.right()
            };
            return Some(Bounds::from_corners(
                point(x0, y0),
                point(x1.max(x0 + px(1.0)), y0 + line_h),
            ));
        }

        let last_layout = self.last_layout.as_ref()?;
        let viewport = self.last_viewport_bounds.unwrap_or(bounds);
        let text_origin_x = self
            .last_bounds
            .map(|b| b.left())
            .unwrap_or(viewport.left());
        let x0 = (text_origin_x + last_layout.x_for_index(disp_start))
            .clamp(viewport.left(), viewport.right());
        let x1 = (text_origin_x + last_layout.x_for_index(disp_end))
            .clamp(viewport.left(), viewport.right());
        Some(Bounds::from_corners(
            point(x0.min(x1), viewport.top()),
            point(x0.max(x1), viewport.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let viewport = self.last_viewport_bounds?;
        if !viewport.contains(&pt) {
            return None;
        }
        if self.style.multiline {
            if self.content.is_empty() {
                return Some(0);
            }
            let utf8_idx = self.index_for_mouse_position(pt);
            return Some(self.offset_to_utf16(utf8_idx));
        }
        let line_point = self.last_bounds?.localize(&pt)?;
        let last_layout = self.last_layout.as_ref()?;
        let disp_idx = last_layout.index_for_x(line_point.x)?;
        let utf8_idx = display_to_content_offset(&self.content, self.style.masked, disp_idx);
        Some(self.offset_to_utf16(utf8_idx))
    }
}

struct InputTextElement {
    input: Entity<StudioTextInput>,
}

enum PrepaintText {
    SingleLine {
        line: Box<ShapedLine>,
        line_x_offset: Pixels,
    },
    MultiLine {
        lines: Vec<WrappedLine>,
        line_height: Pixels,
        text_align: TextAlign,
    },
}

struct InputPrepaint {
    text: Option<PrepaintText>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    decorations: Vec<PaintQuad>,
    scroll_x: f32,
    scroll_y: f32,
    max_scroll_x: f32,
    max_scroll_y: f32,
}

impl IntoElement for InputTextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for InputTextElement {
    type RequestLayoutState = ();
    type PrepaintState = InputPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let input = self.input.read(cx);
        let st = &input.style;
        let line_h = line_height_px(st);

        if !st.multiline {
            let mut style = Style::default();
            style.size.width = relative(1.0).into();
            style.min_size.width = px(0.0).into();
            style.flex_grow = 1.0;
            style.flex_shrink = 1.0;
            style.size.height = px(line_h).into();
            if let Some(ideal_w) = st.intrinsic_content_width {
                let min_w = ideal_w.min(96.0);
                let layout_id = window.request_measured_layout(
                    style,
                    move |known_dimensions, available_space, _window, _cx| {
                        let w = match known_dimensions.width {
                            Some(w) => w,
                            None => match available_space.width {
                                AvailableSpace::Definite(avail) => px(ideal_w).min(avail),
                                AvailableSpace::MaxContent => px(ideal_w),
                                AvailableSpace::MinContent => px(min_w),
                            },
                        };
                        size(w, px(line_h))
                    },
                );
                return (layout_id, ());
            }
            return (window.request_layout(style, [], cx), ());
        }

        let (display_text, runs) = build_display_text_and_runs(input, true);
        let font_size = px(st.font_size);
        let max_lines = st.max_lines.max(1);
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.min_size.width = px(0.0).into();

        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, _cx| {
                let avail_w = match known_dimensions.width {
                    Some(w) => w,
                    None => match available_space.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => {
                            return size(px(0.0), px(line_h));
                        }
                    },
                };
                let wrap_w = (f32::from(avail_w) - CARET_TRAILING_MARGIN).max(16.0);
                let total_h = match window.text_system().shape_text(
                    display_text.clone(),
                    font_size,
                    &runs,
                    Some(px(wrap_w)),
                    None,
                ) {
                    Ok(lines) if !lines.is_empty() => lines
                        .iter()
                        .fold(px(0.0), |acc, l| acc + l.size(px(line_h)).height),
                    _ => px(line_h),
                };
                let max_h = px(line_h * max_lines as f32);
                let clamped_h = total_h.max(px(line_h)).min(max_h);
                size(avail_w, clamped_h)
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let st = &input.style;
        let is_empty = content.is_empty();
        let masked = st.masked && !is_empty;
        let is_focused = input.focus_handle.is_focused(window);
        let follow_caret = input.scroll_follow_caret || (!input.was_focused && is_focused);

        if st.multiline {
            let line_h = px(line_height_px(st));
            let avail_w = f32::from(bounds.size.width).max(16.0);
            let viewport_h = f32::from(bounds.size.height).max(f32::from(line_h));
            let wrap_w = (avail_w - CARET_TRAILING_MARGIN).max(16.0);
            let (display_text, runs) = build_display_text_and_runs(input, true);
            let lines: Vec<WrappedLine> = window
                .text_system()
                .shape_text(
                    display_text,
                    px(st.font_size),
                    &runs,
                    Some(px(wrap_w)),
                    None,
                )
                .map(|v| v.into_iter().collect())
                .unwrap_or_default();

            let total_h = if lines.is_empty() {
                f32::from(line_h)
            } else {
                lines
                    .iter()
                    .fold(0.0_f32, |acc, l| acc + f32::from(l.size(line_h).height))
            };

            let caret_local = if is_empty || lines.is_empty() {
                point(px(0.0), px(0.0))
            } else {
                let disp_cursor = content_to_display_offset(&content, masked, cursor);
                wrapped_caret_position(&lines, disp_cursor, line_h)
            };

            let (scroll_y, max_scroll_y) = compute_vertical_scroll_y(
                input.scroll_y,
                f32::from(caret_local.y),
                f32::from(line_h),
                total_h,
                viewport_h,
                follow_caret,
            );

            let mut selections = Vec::new();
            let cursor_quad = if selected_range.is_empty() || is_empty {
                let caret_x = f32::from(caret_local.x).min((avail_w - CARET_WIDTH).max(0.0));
                let caret_y = f32::from(caret_local.y) - scroll_y;
                Some(fill(
                    Bounds::new(
                        point(
                            bounds.left() + px(caret_x),
                            bounds.top() + px(caret_y + 1.5),
                        ),
                        size(px(CARET_WIDTH), (line_h - px(3.0)).max(px(10.0))),
                    ),
                    st.caret_color,
                ))
            } else {
                let disp_start = content_to_display_offset(&content, masked, selected_range.start);
                let disp_end = content_to_display_offset(&content, masked, selected_range.end);
                build_multiline_selection_quads(
                    &lines,
                    disp_start..disp_end,
                    bounds,
                    line_h,
                    scroll_y,
                    st.selection_bg,
                    &mut selections,
                );
                None
            };

            let mut decorations = Vec::new();
            if !is_empty && !masked && !input.rich_spans.is_empty() {
                let deco_h = px((st.font_size * 0.075).clamp(1.0, 2.5));
                for (range, span_st) in &input.rich_spans {
                    if !span_st.strikethrough || range.is_empty() {
                        continue;
                    }
                    let col = span_st.color.unwrap_or(st.text_color);
                    let mut tmp = Vec::new();
                    build_multiline_selection_quads(
                        &lines,
                        range.start.min(content.len())..range.end.min(content.len()),
                        bounds,
                        line_h,
                        scroll_y,
                        col,
                        &mut tmp,
                    );
                    for mut q in tmp {
                        let mid_y = q.bounds.top() + q.bounds.size.height * 0.5;
                        q.bounds = Bounds::new(
                            point(q.bounds.left(), mid_y - deco_h * 0.5),
                            size(q.bounds.size.width, deco_h),
                        );
                        decorations.push(q);
                    }
                }
            }

            let text_align = match st.align {
                TextHorizontalAlign::Leading => TextAlign::Left,
                TextHorizontalAlign::Center => TextAlign::Center,
                TextHorizontalAlign::Trailing => TextAlign::Right,
            };

            return InputPrepaint {
                text: Some(PrepaintText::MultiLine {
                    lines,
                    line_height: line_h,
                    text_align,
                }),
                cursor: cursor_quad,
                selections,
                decorations,
                scroll_x: 0.0,
                scroll_y,
                max_scroll_x: 0.0,
                max_scroll_y,
            };
        }

        // Single-line text field with horizontal auto-scroll
        let (display_text, runs) = build_display_text_and_runs(input, false);
        let line = window
            .text_system()
            .shape_line(display_text, px(st.font_size), &runs, None);

        let avail_w = f32::from(bounds.size.width).max(1.0);
        let text_w = f32::from(line.width);
        let cursor_x = if is_empty {
            px(0.0)
        } else {
            let disp_cursor = content_to_display_offset(&content, masked, cursor);
            line.x_for_index(disp_cursor)
        };

        let (scroll_x, max_scroll_x) = compute_horizontal_scroll_x(
            input.scroll_x,
            f32::from(cursor_x),
            text_w,
            avail_w,
            follow_caret,
        );

        let line_x_offset = if max_scroll_x > 0.0 {
            px(-scroll_x)
        } else {
            match st.align {
                TextHorizontalAlign::Leading => px(0.0),
                TextHorizontalAlign::Center => px(((avail_w - text_w) * 0.5).max(0.0)),
                TextHorizontalAlign::Trailing => px((avail_w - text_w).max(0.0)),
            }
        };

        let (selections, cursor_quad) = if selected_range.is_empty() || is_empty {
            let caret_x = line_x_offset + cursor_x;
            let caret_x = if max_scroll_x <= 0.0 {
                caret_x
                    .max(px(0.0))
                    .min((bounds.size.width - px(CARET_WIDTH)).max(px(0.0)))
            } else {
                caret_x
            };
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + caret_x, bounds.top() + px(1.0)),
                        size(
                            px(CARET_WIDTH),
                            (bounds.size.height - px(2.0)).max(px(10.0)),
                        ),
                    ),
                    st.caret_color,
                )),
            )
        } else {
            let disp_start = content_to_display_offset(&content, masked, selected_range.start);
            let disp_end = content_to_display_offset(&content, masked, selected_range.end);
            (
                vec![fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line_x_offset + line.x_for_index(disp_start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line_x_offset + line.x_for_index(disp_end),
                            bounds.bottom(),
                        ),
                    ),
                    st.selection_bg,
                )],
                None,
            )
        };

        let mut decorations = Vec::new();
        if !is_empty && !masked && !input.rich_spans.is_empty() {
            let deco_h = px((st.font_size * 0.075).clamp(1.0, 2.5));
            let mid_y = bounds.top() + bounds.size.height * 0.5 - deco_h * 0.5;
            for (range, span_st) in &input.rich_spans {
                if !span_st.strikethrough || range.is_empty() {
                    continue;
                }
                let s = range.start.min(content.len());
                let e = range.end.min(content.len());
                if s >= e {
                    continue;
                }
                let x0 = bounds.left() + line_x_offset + line.x_for_index(s);
                let x1 = bounds.left() + line_x_offset + line.x_for_index(e);
                let col = span_st.color.unwrap_or(st.text_color);
                if x1 > x0 {
                    decorations.push(fill(
                        Bounds::new(point(x0, mid_y), size(x1 - x0, deco_h)),
                        col,
                    ));
                }
            }
        }

        InputPrepaint {
            text: Some(PrepaintText::SingleLine {
                line: Box::new(line),
                line_x_offset,
            }),
            cursor: cursor_quad,
            selections,
            decorations,
            scroll_x,
            scroll_y: 0.0,
            max_scroll_x,
            max_scroll_y: 0.0,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let is_focused = focus_handle.is_focused(window);
        let selections = std::mem::take(&mut prepaint.selections);
        let decorations = std::mem::take(&mut prepaint.decorations);
        let cursor = prepaint.cursor.take();
        let text = prepaint.text.take();

        match text {
            Some(PrepaintText::SingleLine {
                line,
                line_x_offset,
            }) => {
                let origin = point(bounds.origin.x + line_x_offset, bounds.origin.y);
                let clip_bounds = Bounds::from_corners(
                    point(bounds.left(), bounds.top() - px(2.0)),
                    point(bounds.right(), bounds.bottom() + px(2.0)),
                )
                .intersect(&window.content_mask().bounds);

                window.with_content_mask(
                    Some(ContentMask {
                        bounds: clip_bounds,
                    }),
                    |window| {
                        for sel in selections {
                            window.paint_quad(sel);
                        }
                        let _ = line.paint(origin, bounds.size.height, window, cx);
                        for deco in decorations {
                            window.paint_quad(deco);
                        }
                        if is_focused && let Some(cursor_quad) = cursor {
                            window.paint_quad(cursor_quad);
                        }
                    },
                );

                let scroll_x = prepaint.scroll_x;
                let max_scroll_x = prepaint.max_scroll_x;
                self.input.update(cx, |input, cx| {
                    let text_bounds = Bounds::new(origin, bounds.size);
                    input.last_layout = Some(*line);
                    input.last_bounds = Some(text_bounds);
                    input.last_wrapped_lines.clear();
                    input.last_viewport_bounds = Some(bounds);
                    input.scroll_x = scroll_x;
                    input.scroll_y = 0.0;
                    input.last_max_scroll_x = max_scroll_x;
                    input.last_max_scroll_y = 0.0;
                    input.scroll_follow_caret = false;
                    if input.was_focused && !is_focused {
                        cx.emit(TextInputEvent::Blurred(input.content.to_string()));
                    }
                    input.was_focused = is_focused;
                });
            }
            Some(PrepaintText::MultiLine {
                lines,
                line_height,
                text_align,
            }) => {
                let scroll_y = prepaint.scroll_y;
                let max_scroll_y = prepaint.max_scroll_y;
                let clip_bounds = bounds.intersect(&window.content_mask().bounds);

                window.with_content_mask(
                    Some(ContentMask {
                        bounds: clip_bounds,
                    }),
                    |window| {
                        for sel in selections {
                            window.paint_quad(sel);
                        }
                        let mut y_offset = bounds.top() - px(scroll_y);
                        for line in &lines {
                            let para_h = line.size(line_height).height;
                            if y_offset + para_h >= bounds.top() - line_height
                                && y_offset <= bounds.bottom() + line_height
                            {
                                let _ = line.paint(
                                    point(bounds.left(), y_offset),
                                    line_height,
                                    text_align,
                                    Some(bounds),
                                    window,
                                    cx,
                                );
                            }
                            y_offset += para_h;
                        }
                        for deco in decorations {
                            window.paint_quad(deco);
                        }
                        if is_focused && let Some(cursor_quad) = cursor {
                            window.paint_quad(cursor_quad);
                        }
                    },
                );

                self.input.update(cx, |input, cx| {
                    input.last_layout = None;
                    input.last_bounds = Some(bounds);
                    input.last_wrapped_lines = lines;
                    input.last_line_height = line_height;
                    input.last_viewport_bounds = Some(bounds);
                    input.scroll_x = 0.0;
                    input.scroll_y = scroll_y;
                    input.last_max_scroll_x = 0.0;
                    input.last_max_scroll_y = max_scroll_y;
                    input.scroll_follow_caret = false;
                    if input.was_focused && !is_focused {
                        cx.emit(TextInputEvent::Blurred(input.content.to_string()));
                    }
                    input.was_focused = is_focused;
                });
            }
            None => {}
        }
    }
}

impl Focusable for StudioTextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for StudioTextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pad_top = self.style.pad_top.unwrap_or(self.style.pad_y);
        let pad_right = self.style.pad_right.unwrap_or(self.style.pad_x);
        let pad_bottom = self.style.pad_bottom.unwrap_or(self.style.pad_y);
        let pad_left = self.style.pad_left.unwrap_or(self.style.pad_x);
        let mut container = div()
            .flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .key_context("StudioTextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .pt(px(pad_top))
            .pr(px(pad_right))
            .pb(px(pad_bottom))
            .pl(px(pad_left))
            .rounded(px(self.style.radius))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel));

        if !self.style.multiline {
            container = container.items_center();
        }
        if let Some(bg) = self.style.bg_color {
            container = container.bg(bg);
        }

        container.child(InputTextElement { input: cx.entity() })
    }
}

fn line_height_px(style: &TextInputStyle) -> f32 {
    if let Some(line_height) = style.line_height {
        line_height.max(1.0)
    } else if style.multiline {
        (style.font_size * 1.40).max(17.0)
    } else {
        (style.font_size * 1.32).max(16.0)
    }
}

fn build_display_text_and_runs(
    input: &StudioTextInput,
    allow_newlines: bool,
) -> (SharedString, Vec<TextRun>) {
    let st = &input.style;
    let is_empty = input.content.is_empty();
    let masked = st.masked && !is_empty;

    let (raw_text, text_color) = if is_empty {
        (input.placeholder.clone(), st.placeholder_color)
    } else if masked {
        (
            SharedString::from("•".repeat(input.content.chars().count())),
            st.text_color,
        )
    } else {
        (input.content.clone(), st.text_color)
    };

    // Keep byte lengths identical (1-byte '\r'/'\n' -> 1-byte ' ') so single-line `shape_line`
    // never trips its no-newline invariant even if external state contains line breaks.
    let display_text = if !allow_newlines && raw_text.contains(['\r', '\n']) {
        SharedString::from(raw_text.replace(['\r', '\n'], " "))
    } else {
        raw_text
    };

    let family = if st.font_family.is_empty() {
        crate::fonts::ui_font_family()
    } else {
        st.font_family.clone()
    };
    let mut font = gpui::font(family);
    font.weight = st.font_weight;
    if st.italic {
        font.style = gpui::FontStyle::Italic;
    }
    if st.tabular_nums {
        font.features = gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".to_string(), 1)]));
    }

    let run = TextRun {
        len: display_text.len(),
        font,
        color: text_color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };

    let runs = if display_text.is_empty() {
        Vec::new()
    } else if !is_empty && !masked && !input.rich_spans.is_empty() {
        let total = display_text.len();
        let mut cuts: Vec<usize> = vec![0, total];
        for (r, _) in &input.rich_spans {
            cuts.push(r.start.min(total));
            cuts.push(r.end.min(total));
        }
        if let Some(marked) = input.marked_range.as_ref()
            && marked.end <= total
        {
            cuts.push(marked.start);
            cuts.push(marked.end);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let deco_thick = px((st.font_size * 0.075).clamp(1.0, 2.5));
        let mut out = Vec::with_capacity(cuts.len());
        for pair in cuts.windows(2) {
            let s = pair[0];
            let e = pair[1];
            if s >= e {
                continue;
            }
            let span_st = input
                .rich_spans
                .iter()
                .find(|(r, _)| s >= r.start && e <= r.end)
                .map(|(_, st)| st);
            let in_marked = input
                .marked_range
                .as_ref()
                .is_some_and(|m| m.end <= total && s >= m.start && e <= m.end);
            let mut f = run.font.clone();
            let col = span_st.and_then(|sp| sp.color).unwrap_or(text_color);
            if let Some(sp) = span_st {
                f.weight = if sp.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                };
            }
            let ul = in_marked || span_st.is_some_and(|sp| sp.underline);
            out.push(TextRun {
                len: e - s,
                font: f,
                color: col,
                background_color: span_st.and_then(|sp| sp.bg),
                underline: ul.then_some(UnderlineStyle {
                    color: Some(col),
                    thickness: if in_marked { px(1.0) } else { deco_thick },
                    wavy: false,
                }),
                // Strikethrough is painted explicitly via `decorations` quads so multi-run
                // GPUI `WrappedLine::paint` never drops strikethrough on non-first runs.
                strikethrough: None,
            });
        }
        out
    } else if !is_empty
        && !masked
        && let Some(marked) = input.marked_range.as_ref()
        && marked.end <= display_text.len()
    {
        vec![
            TextRun {
                len: marked.start,
                ..run.clone()
            },
            TextRun {
                len: marked.end - marked.start,
                underline: Some(UnderlineStyle {
                    color: Some(run.color),
                    thickness: px(1.0),
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: display_text.len() - marked.end,
                ..run
            },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect()
    } else {
        vec![run]
    };

    (display_text, runs)
}

#[derive(Debug, Clone, Copy)]
struct VisualRow {
    start_byte: usize,
    end_byte: usize,
    start_x: Pixels,
    end_x: Pixels,
    row_in_line: usize,
}

fn visual_rows_for_wrapped_line(line: &WrappedLine) -> Vec<VisualRow> {
    let unwrapped = &line.unwrapped_layout;
    let boundaries = &line.wrap_boundaries;
    let row_count = boundaries.len() + 1;
    let mut rows = Vec::with_capacity(row_count);

    for row_idx in 0..row_count {
        let (start_byte, start_x) = if row_idx == 0 {
            (0, px(0.0))
        } else {
            let wb = boundaries[row_idx - 1];
            let glyph = &unwrapped.runs[wb.run_ix].glyphs[wb.glyph_ix];
            (glyph.index, glyph.position.x)
        };
        let (end_byte, end_x) = if row_idx < boundaries.len() {
            let wb = boundaries[row_idx];
            let glyph = &unwrapped.runs[wb.run_ix].glyphs[wb.glyph_ix];
            (glyph.index, glyph.position.x)
        } else {
            (line.len(), unwrapped.width)
        };
        rows.push(VisualRow {
            start_byte,
            end_byte,
            start_x,
            end_x,
            row_in_line: row_idx,
        });
    }
    rows
}

fn wrapped_caret_position(
    lines: &[WrappedLine],
    disp_index: usize,
    line_h: Pixels,
) -> Point<Pixels> {
    let mut para_start = 0_usize;
    let mut para_top_y = px(0.0);

    for (line_idx, line) in lines.iter().enumerate() {
        let para_end = para_start + line.len();
        let is_last_para = line_idx + 1 == lines.len();
        if disp_index <= para_end || is_last_para {
            let local_idx = disp_index.saturating_sub(para_start).min(line.len());
            let rows = visual_rows_for_wrapped_line(line);
            let mut chosen = *rows
                .last()
                .expect("wrapped line always has at least one visual row");
            for (r_idx, row) in rows.iter().enumerate() {
                let is_last_row = r_idx + 1 == rows.len();
                if is_last_row || local_idx < row.end_byte {
                    chosen = *row;
                    break;
                }
            }
            let x = (line.unwrapped_layout.x_for_index(local_idx) - chosen.start_x).max(px(0.0));
            let y = para_top_y + line_h * chosen.row_in_line as f32;
            return point(x, y);
        }
        para_top_y += line.size(line_h).height;
        para_start = para_end + 1;
    }

    point(px(0.0), px(0.0))
}

fn wrapped_index_for_content_point(
    lines: &[WrappedLine],
    content_pt: Point<Pixels>,
    line_h: Pixels,
) -> usize {
    let mut para_start = 0_usize;
    let mut y_cursor = px(0.0);

    for line in lines {
        let para_h = line.size(line_h).height;
        if content_pt.y < y_cursor + para_h {
            let local_pt = point(
                content_pt.x.max(px(0.0)),
                (content_pt.y - y_cursor).max(px(0.0)),
            );
            let local_idx = match line.closest_index_for_position(local_pt, line_h) {
                Ok(i) | Err(i) => i.min(line.len()),
            };
            return para_start + local_idx;
        }
        y_cursor += para_h;
        para_start += line.len() + 1;
    }

    // Past the bottom of the last paragraph: clamp to end of text.
    para_start.saturating_sub(1)
}

fn build_multiline_selection_quads(
    lines: &[WrappedLine],
    selected_disp: Range<usize>,
    bounds: Bounds<Pixels>,
    line_h: Pixels,
    scroll_y: f32,
    selection_bg: Hsla,
    out: &mut Vec<PaintQuad>,
) {
    let mut para_start = 0_usize;
    let mut para_top_y = px(0.0);

    for line in lines {
        let para_end = para_start + line.len();
        let rows = visual_rows_for_wrapped_line(line);
        let row_count = rows.len();

        for (row_idx, row) in rows.into_iter().enumerate() {
            let row_global_start = para_start + row.start_byte;
            let row_global_end = para_start + row.end_byte;
            let sel_start = selected_disp.start.max(row_global_start);
            let sel_end = selected_disp.end.min(row_global_end);
            let includes_newline = row_idx + 1 == row_count
                && selected_disp.start <= para_end
                && selected_disp.end > para_end;

            if sel_start < sel_end || includes_newline {
                let x0 = if sel_start < sel_end {
                    (line.unwrapped_layout.x_for_index(sel_start - para_start) - row.start_x)
                        .max(px(0.0))
                } else {
                    (row.end_x - row.start_x).max(px(0.0))
                };
                let mut x1 = if sel_start < sel_end {
                    (line.unwrapped_layout.x_for_index(sel_end - para_start) - row.start_x).max(x0)
                } else {
                    x0
                };
                if includes_newline {
                    x1 = (x1 + px(6.0)).min(bounds.size.width);
                }
                let row_y =
                    bounds.top() + para_top_y + line_h * row.row_in_line as f32 - px(scroll_y);
                out.push(fill(
                    Bounds::from_corners(
                        point(bounds.left() + x0, row_y),
                        point(bounds.left() + x1, row_y + line_h),
                    ),
                    selection_bg,
                ));
            }
        }

        para_top_y += line.size(line_h).height;
        para_start = para_end + 1;
    }
}

fn compute_horizontal_scroll_x(
    current_scroll_x: f32,
    cursor_x: f32,
    text_w: f32,
    avail_w: f32,
    follow_caret: bool,
) -> (f32, f32) {
    let overflow = (text_w - avail_w).max(0.0);
    if overflow <= 0.0 {
        return (0.0, 0.0);
    }
    let max_scroll = overflow + CARET_TRAILING_MARGIN;
    let mut sx = current_scroll_x.clamp(0.0, max_scroll);
    if follow_caret {
        if cursor_x + CARET_TRAILING_MARGIN > sx + avail_w {
            sx = cursor_x + CARET_TRAILING_MARGIN - avail_w;
        } else if cursor_x < sx {
            sx = cursor_x;
        }
        sx = sx.clamp(0.0, max_scroll);
    }
    (sx, max_scroll)
}

fn compute_vertical_scroll_y(
    current_scroll_y: f32,
    caret_y: f32,
    line_h: f32,
    total_h: f32,
    viewport_h: f32,
    follow_caret: bool,
) -> (f32, f32) {
    let max_scroll = (total_h - viewport_h).max(0.0);
    if max_scroll <= 0.0 {
        return (0.0, 0.0);
    }
    let mut sy = current_scroll_y.clamp(0.0, max_scroll);
    if follow_caret {
        if caret_y < sy {
            sy = caret_y;
        } else if caret_y + line_h > sy + viewport_h {
            sy = caret_y + line_h - viewport_h;
        }
        sy = sy.clamp(0.0, max_scroll);
    }
    (sy, max_scroll)
}

/// Truncates `text` to at most `max_len` Unicode scalar values (`char`s).
pub fn truncate_unicode_scalars(text: &str, max_len: usize) -> String {
    refinel_core::interaction::truncate_text_scalars(text, Some(max_len))
}

/// Replaces `content[start..end]` with `inserted`, enforcing an optional Unicode-scalar
/// `max_length` limit and returning `(updated_string, new_caret_byte_offset)`.
pub fn replace_text_with_max_length(
    content: &str,
    start: usize,
    end: usize,
    inserted: &str,
    max_length: Option<usize>,
) -> (String, usize) {
    let start = start.min(content.len());
    let end = end.clamp(start, content.len());
    let prefix = &content[..start];
    let suffix = &content[end..];
    let Some(max_len) = max_length else {
        let updated = format!("{prefix}{inserted}{suffix}");
        return (updated, start + inserted.len());
    };
    let kept_scalars = prefix.chars().count() + suffix.chars().count();
    let remaining_capacity = max_len.saturating_sub(kept_scalars);
    let clipped_insert: String = inserted.chars().take(remaining_capacity).collect();
    let candidate = format!("{prefix}{clipped_insert}{suffix}");
    let updated = truncate_unicode_scalars(&candidate, max_len);
    let mut new_pos = (start + clipped_insert.len()).min(updated.len());
    while new_pos > 0 && !updated.is_char_boundary(new_pos) {
        new_pos -= 1;
    }
    (updated, new_pos)
}

fn sanitize_inserted_text(
    text: &str,
    multiline: bool,
    replace_newlines_with_space: bool,
) -> String {
    if multiline {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else if replace_newlines_with_space {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ")
    } else {
        text.replace(['\r', '\n'], "")
    }
}

fn content_to_display_offset(content: &str, masked: bool, offset: usize) -> usize {
    let clamped = offset.min(content.len());
    if !masked {
        return clamped;
    }
    let mut safe = clamped;
    while safe > 0 && !content.is_char_boundary(safe) {
        safe -= 1;
    }
    content[..safe].chars().count() * '•'.len_utf8()
}

fn display_to_content_offset(content: &str, masked: bool, disp_offset: usize) -> usize {
    if !masked {
        return disp_offset.min(content.len());
    }
    let char_idx = disp_offset / '•'.len_utf8();
    content
        .char_indices()
        .nth(char_idx)
        .map(|(byte_idx, _)| byte_idx)
        .unwrap_or(content.len())
}

fn reconcile_echo_and_value(
    content: &mut SharedString,
    last_external: &mut String,
    pending_echoes: &mut VecDeque<String>,
    external: &str,
) -> bool {
    *last_external = external.to_string();
    if let Some(idx) = pending_echoes.iter().position(|p| p == external) {
        for _ in 0..=idx {
            pending_echoes.pop_front();
        }
        false
    } else {
        pending_echoes.clear();
        if content.as_ref() != external {
            *content = SharedString::from(external.to_string());
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_scroll_stays_zero_when_text_fits() {
        let (sx, max_sx) = compute_horizontal_scroll_x(20.0, 80.0, 120.0, 200.0, true);
        assert_eq!(sx, 0.0);
        assert_eq!(max_sx, 0.0);

        // Exact-fit centered text (such as an inline canvas editor) must not scroll just to
        // reserve trailing caret margin, which would shift the text left while editing.
        let (sx_exact, max_exact) = compute_horizontal_scroll_x(0.0, 100.0, 100.0, 100.0, true);
        assert_eq!(sx_exact, 0.0);
        assert_eq!(max_exact, 0.0);
    }

    #[test]
    fn horizontal_scroll_follows_caret_right_and_left() {
        // Text overflows 100px box (text_w=240, max_scroll=143)
        let (sx, max_sx) = compute_horizontal_scroll_x(0.0, 240.0, 240.0, 100.0, true);
        assert_eq!(max_sx, 143.0);
        assert_eq!(sx, 143.0);

        // Moving caret back to 50px pulls scroll left so caret stays visible at left edge.
        let (sx_left, _) = compute_horizontal_scroll_x(sx, 50.0, 240.0, 100.0, true);
        assert_eq!(sx_left, 50.0);

        // Moving caret inside visible window [50, 147] does not jump scroll.
        let (sx_mid, _) = compute_horizontal_scroll_x(sx_left, 110.0, 240.0, 100.0, true);
        assert_eq!(sx_mid, 50.0);

        // Manual scroll (follow_caret=false) preserves user scroll clamped to max_scroll.
        let (sx_manual, _) = compute_horizontal_scroll_x(30.0, 240.0, 240.0, 100.0, false);
        assert_eq!(sx_manual, 30.0);
    }

    #[test]
    fn vertical_scroll_follows_caret_and_clamps() {
        // 7 lines * 17px = 119px total inside 5-line (85px) viewport -> max_scroll = 34px.
        let (sy, max_sy) = compute_vertical_scroll_y(0.0, 102.0, 17.0, 119.0, 85.0, true);
        assert_eq!(max_sy, 34.0);
        assert_eq!(sy, 34.0);

        // Moving caret to line 0 scrolls back to top.
        let (sy_top, _) = compute_vertical_scroll_y(sy, 0.0, 17.0, 119.0, 85.0, true);
        assert_eq!(sy_top, 0.0);

        // Content shrinking to fit viewport resets scroll to 0.
        let (sy_fit, max_fit) = compute_vertical_scroll_y(34.0, 17.0, 17.0, 51.0, 85.0, false);
        assert_eq!(sy_fit, 0.0);
        assert_eq!(max_fit, 0.0);
    }

    #[test]
    fn sanitize_preserves_newlines_only_for_multiline() {
        assert_eq!(
            sanitize_inserted_text("a\r\nb\rc\nd", true, true),
            "a\nb\nc\nd"
        );
        assert_eq!(sanitize_inserted_text("a\r\nb\nc", false, true), "a b c");
        assert_eq!(sanitize_inserted_text("a\r\nb\nc", false, false), "abc");
    }

    #[test]
    fn reconcile_clears_focused_input_after_rapid_type_and_submit_reset() {
        let mut content = SharedString::from("Buy groceries");
        let mut last_external = String::new();
        let mut pending_echoes = VecDeque::from(["Buy groceries".to_string()]);

        // Echo for the user's typing matches pending_echoes and does not overwrite content.
        assert!(!reconcile_echo_and_value(
            &mut content,
            &mut last_external,
            &mut pending_echoes,
            "Buy groceries",
        ));
        assert_eq!(content.as_ref(), "Buy groceries");
        assert_eq!(last_external, "Buy groceries");
        assert!(pending_echoes.is_empty());

        // Immediate action reset back to "" clears the input even while focused.
        assert!(reconcile_echo_and_value(
            &mut content,
            &mut last_external,
            &mut pending_echoes,
            "",
        ));
        assert_eq!(content.as_ref(), "");
        assert_eq!(last_external, "");
    }

    #[test]
    fn max_length_enforces_unicode_scalar_limit_with_emoji_and_cjk() {
        assert_eq!(truncate_unicode_scalars("a😀b🎉c", 3), "a😀b");
        assert_eq!(truncate_unicode_scalars("こんにちは世界", 5), "こんにちは");

        // Appending past limit rejects overflow cleanly and keeps valid UTF-8 caret.
        let (updated, caret) =
            replace_text_with_max_length("a😀b", "a😀b".len(), "a😀b".len(), "cd", Some(3));
        assert_eq!(updated, "a😀b");
        assert_eq!(caret, "a😀b".len());

        // Inserting into middle consumes only remaining capacity.
        let (mid, mid_caret) = replace_text_with_max_length("ab", 1, 1, "😀🎉x", Some(4));
        assert_eq!(mid, "a😀🎉b");
        assert_eq!(mid_caret, "a😀🎉".len());
        assert!(mid.is_char_boundary(mid_caret));
    }
}
