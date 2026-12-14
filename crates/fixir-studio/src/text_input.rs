use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, GlobalElementId, Hsla,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use std::collections::VecDeque;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    studio_text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Enter,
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
        KeyBinding::new("shift-left", SelectLeft, Some("StudioTextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("StudioTextInput")),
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
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, Some("StudioTextInput")),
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
    pub text_color: Hsla,
    pub placeholder_color: Hsla,
    pub selection_bg: Hsla,
    pub caret_color: Hsla,
    pub bg_color: Option<Hsla>,
    pub radius: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub align: TextHorizontalAlign,
    pub masked: bool,
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self {
            font_family: crate::fonts::ui_font_family(),
            font_weight: FontWeight::NORMAL,
            font_size: 12.5,
            text_color: gpui::white(),
            placeholder_color: gpui::white().opacity(0.38),
            selection_bg: gpui::hsla(0.58, 0.9, 0.55, 0.30),
            caret_color: gpui::hsla(0.58, 0.95, 0.55, 1.0),
            bg_color: None,
            radius: 8.0,
            pad_x: 9.0,
            pad_y: 5.0,
            align: TextHorizontalAlign::Leading,
            masked: false,
        }
    }
}

/// Borderless, IME-capable single-line GPUI text input used by both canvas `text-field` nodes
/// and Studio Inspector / AI Chat inputs.
pub struct StudioTextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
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
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::from(init_str.clone()),
            placeholder: SharedString::from(placeholder.into()),
            selected_range: len..len,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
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

    pub fn set_text(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        let s: String = next.into();
        self.content = SharedString::from(s.clone());
        self.last_external = s;
        self.pending_echoes.clear();
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    /// Echo-reconciling sync from external runtime state (never stutters during fast typing!).
    pub fn sync_external(
        &mut self,
        external: &str,
        placeholder: &str,
        style: TextInputStyle,
        is_focused: bool,
    ) {
        self.style = style;
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = SharedString::from(placeholder.to_string());
        }
        if self.last_external != external {
            self.last_external = external.to_string();
            if let Some(idx) = self.pending_echoes.iter().position(|p| p == external) {
                for _ in 0..=idx {
                    self.pending_echoes.pop_front();
                }
            } else {
                self.pending_echoes.clear();
                if self.content.as_ref() != external {
                    self.content = SharedString::from(external.to_string());
                    let len = self.content.len();
                    self.selected_range = len..len;
                    self.selection_reversed = false;
                    self.marked_range = None;
                }
            }
        } else if !is_focused && self.content.as_ref() != external && self.pending_echoes.is_empty()
        {
            self.content = SharedString::from(external.to_string());
            let len = self.content.len();
            self.selected_range = len..len;
        }
    }

    pub fn update_style_and_placeholder(&mut self, placeholder: &str, style: TextInputStyle) {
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
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn enter(&mut self, _: &Enter, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submitted(self.content.to_string()));
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', " "), window, cx);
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
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = offset.min(self.content.len());
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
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

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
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

        let sanitized = new_text.replace(['\r', '\n'], "");
        let updated = format!(
            "{}{}{}",
            &self.content[..start],
            sanitized,
            &self.content[end..]
        );
        self.content = SharedString::from(updated);
        let new_pos = start + sanitized.len();
        self.selected_range = new_pos..new_pos;
        self.selection_reversed = false;
        self.marked_range = None;
        self.emit_change(cx);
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

        let updated = format!(
            "{}{}{}",
            &self.content[..start],
            new_text,
            &self.content[end..]
        );
        self.content = SharedString::from(updated);
        if !new_text.is_empty() {
            self.marked_range = Some(start..start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|nr| (nr.start + start).min(self.content.len())..(nr.end + start).min(self.content.len()))
            .unwrap_or_else(|| start + new_text.len()..start + new_text.len());
        self.emit_change(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&pt)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.index_for_x(line_point.x)?;
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct InputTextElement {
    input: Entity<StudioTextInput>,
}

struct InputPrepaint {
    line: Option<ShapedLine>,
    line_x_offset: Pixels,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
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
        let font_size = self.input.read(cx).style.font_size;
        let line_h = (font_size * 1.32).max(16.0);
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = px(line_h).into();
        (window.request_layout(style, [], cx), ())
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
        let (display_text, text_color) = if is_empty {
            (input.placeholder.clone(), st.placeholder_color)
        } else if masked {
            (
                SharedString::from("•".repeat(content.chars().count())),
                st.text_color,
            )
        } else {
            (content.clone(), st.text_color)
        };

        let family = if st.font_family.is_empty() {
            crate::fonts::ui_font_family()
        } else {
            st.font_family.clone()
        };
        let mut font = gpui::font(family);
        font.weight = st.font_weight;

        let run = TextRun {
            len: display_text.len(),
            font,
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if !is_empty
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
        } else if display_text.is_empty() {
            Vec::new()
        } else {
            vec![run]
        };

        let line = window
            .text_system()
            .shape_line(display_text, px(st.font_size), &runs, None);

        let avail_w = f32::from(bounds.size.width);
        let text_w = f32::from(line.width);
        let line_x_offset = match st.align {
            TextHorizontalAlign::Leading => px(0.0),
            TextHorizontalAlign::Center => px(((avail_w - text_w) * 0.5).max(0.0)),
            TextHorizontalAlign::Trailing => px((avail_w - text_w).max(0.0)),
        };

        let cursor_x = if is_empty {
            px(0.0)
        } else {
            let disp_cursor = content_to_display_offset(&content, masked, cursor);
            line.x_for_index(disp_cursor)
        };
        let (selection, cursor_quad) = if selected_range.is_empty() || is_empty {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + line_x_offset + cursor_x, bounds.top() + px(1.0)),
                        size(px(1.75), (bounds.size.height - px(2.0)).max(px(10.0))),
                    ),
                    st.caret_color,
                )),
            )
        } else {
            let disp_start = content_to_display_offset(&content, masked, selected_range.start);
            let disp_end = content_to_display_offset(&content, masked, selected_range.end);
            (
                Some(fill(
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
                )),
                None,
            )
        };

        InputPrepaint {
            line: Some(line),
            line_x_offset,
            cursor: cursor_quad,
            selection,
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
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let line = prepaint.line.take().unwrap();
        let origin = point(bounds.origin.x + prepaint.line_x_offset, bounds.origin.y);
        let _ = line.paint(origin, bounds.size.height, window, cx);

        let is_focused = focus_handle.is_focused(window);
        if is_focused
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, cx| {
            let text_bounds = Bounds::new(origin, bounds.size);
            input.last_layout = Some(line);
            input.last_bounds = Some(text_bounds);
            if input.was_focused && !is_focused {
                cx.emit(TextInputEvent::Blurred(input.content.to_string()));
            }
            input.was_focused = is_focused;
        });
    }
}

impl Focusable for StudioTextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for StudioTextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut container = div()
            .flex()
            .items_center()
            .w_full()
            .overflow_hidden()
            .key_context("StudioTextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .px(px(self.style.pad_x))
            .py(px(self.style.pad_y))
            .rounded(px(self.style.radius))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move));

        if let Some(bg) = self.style.bg_color {
            container = container.bg(bg);
        }

        container.child(InputTextElement { input: cx.entity() })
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
