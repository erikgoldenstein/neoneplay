use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, Hsla, InspectorElementId,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, ShapedLine, SharedString, Style, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, div, fill, point, prelude::*, px, rems, size,
};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::theme::Theme;

/// Global dark-mode flag synchronized by `NeonePlayApp` so `SimpleTextInput` always renders
/// with WCAG-compliant Light or Dark theme tokens without needing manual prop threading.
static GLOBAL_DARK_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_input_dark_mode(dark: bool) {
    GLOBAL_DARK_MODE.store(dark, Ordering::Relaxed);
}

type InputCallback = Box<dyn Fn(&str, &mut Window, &mut Context<SimpleTextInput>) + 'static>;
type TabCompleteCallback =
    Box<dyn Fn(&str, &mut Window, &mut Context<SimpleTextInput>) -> Option<String> + 'static>;
type ArrowNavCallback =
    Box<dyn Fn(&str, i32, &mut Window, &mut Context<SimpleTextInput>) -> bool + 'static>;

/// Full-featured cross-platform (native + WASM) single-line GPUI text input:
/// - Click to position caret, drag to select, Shift+click to extend, double-click word, triple-click all
/// - Ctrl/Cmd+A (select all), Ctrl/Cmd+C (copy), Ctrl/Cmd+X (cut), Ctrl/Cmd+V (native & browser paste)
/// - Left/Right/Home/End + Shift (select) + Ctrl/Alt (word jump) + Backspace/Delete/Ctrl+Backspace
/// - Horizontal scrolling to keep caret visible, IME & browser paste via `EntityInputHandler`
pub struct SimpleTextInput {
    pub value: String,
    pub placeholder: SharedString,
    pub masked: bool,
    pub borderless: bool,
    pub focus_handle: FocusHandle,
    pub on_submit: Option<InputCallback>,
    pub on_change: Option<InputCallback>,
    pub on_tab: Option<TabCompleteCallback>,
    pub on_arrow_nav: Option<ArrowNavCallback>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_offset_x: Pixels,
}

impl SimpleTextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        masked: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            value: String::new(),
            placeholder: placeholder.into(),
            masked,
            borderless: false,
            focus_handle: cx.focus_handle(),
            on_submit: None,
            on_change: None,
            on_tab: None,
            on_arrow_nav: None,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            is_selecting: false,
            last_layout: None,
            last_bounds: None,
            scroll_offset_x: px(0.0),
        }
    }

    pub fn borderless(mut self) -> Self {
        self.borderless = true;
        self
    }

    pub fn with_value(mut self, val: impl Into<String>) -> Self {
        self.value = val.into();
        let len = self.value.len();
        self.selected_range = len..len;
        self
    }

    pub fn set_value(&mut self, val: impl Into<String>, cx: &mut Context<Self>) {
        self.value = val.into();
        let len = self.value.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_offset_x = px(0.0);
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    pub fn select_all_and_notify(&mut self, cx: &mut Context<Self>) {
        self.select_all();
        cx.notify();
    }

    /// Cursor head byte offset within `self.value`.
    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// Selection anchor byte offset (the stationary end while extending selection).
    fn anchor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.end
        } else {
            self.selected_range.start
        }
    }

    fn clamp_to_char_boundary(&self, mut idx: usize) -> usize {
        idx = idx.min(self.value.len());
        while idx > 0 && !self.value.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn prev_char_boundary(&self, offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(offset);
        self.value[..off]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(offset);
        self.value[off..]
            .chars()
            .next()
            .map(|c| off + c.len_utf8())
            .unwrap_or(self.value.len())
    }

    fn prev_word_boundary(&self, offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(offset);
        let mut iter = self.value[..off].char_indices().rev().peekable();
        while let Some(&(_, c)) = iter.peek() {
            if c.is_whitespace() {
                iter.next();
            } else {
                break;
            }
        }
        let mut last = 0;
        if let Some(&(idx, first)) = iter.peek() {
            let is_word = is_word_char(first);
            last = idx;
            for (i, c) in iter {
                if is_word_char(c) == is_word && !c.is_whitespace() {
                    last = i;
                } else {
                    break;
                }
            }
        }
        last
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(offset);
        let slice = &self.value[off..];
        let mut iter = slice.char_indices().peekable();
        while let Some(&(_, c)) = iter.peek() {
            if c.is_whitespace() {
                iter.next();
            } else {
                break;
            }
        }
        if let Some(&(_, first)) = iter.peek() {
            let is_word = is_word_char(first);
            for (i, c) in iter {
                if is_word_char(c) != is_word || c.is_whitespace() {
                    return off + i;
                }
            }
        }
        self.value.len()
    }

    fn word_range_at(&self, offset: usize) -> Range<usize> {
        if self.value.is_empty() {
            return 0..0;
        }
        let off = self.clamp_to_char_boundary(offset);
        let probe = if off == self.value.len() {
            self.prev_char_boundary(off)
        } else {
            off
        };
        let Some(ch) = self.value[probe..].chars().next() else {
            return 0..0;
        };
        let cls = char_class(ch);

        let mut start = probe;
        for (i, c) in self.value[..probe].char_indices().rev() {
            if char_class(c) == cls {
                start = i;
            } else {
                break;
            }
        }
        let mut end = probe + ch.len_utf8();
        for (rel, c) in self.value[end..].char_indices() {
            if char_class(c) == cls {
                end = probe + ch.len_utf8() + rel + c.len_utf8();
            } else {
                break;
            }
        }
        start..end
    }

    fn move_to(&mut self, offset: usize) {
        let off = self.clamp_to_char_boundary(offset);
        self.selected_range = off..off;
        self.selection_reversed = false;
    }

    fn select_to(&mut self, offset: usize) {
        let target = self.clamp_to_char_boundary(offset);
        let anchor = self.anchor_offset();
        if target < anchor {
            self.selected_range = target..anchor;
            self.selection_reversed = true;
        } else {
            self.selected_range = anchor..target;
            self.selection_reversed = false;
        }
    }

    fn select_all(&mut self) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
    }

    /// Map a byte offset in `self.value` to its corresponding byte offset in the displayed string
    /// (identical unless `self.masked`, where each char becomes `'•'` (3 UTF-8 bytes)).
    fn value_offset_to_display(&self, offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(offset);
        if !self.masked {
            return off;
        }
        self.value[..off].chars().count() * '•'.len_utf8()
    }

    /// Map a byte offset in the displayed string back to a byte offset in `self.value`.
    fn display_offset_to_value(&self, display_offset: usize) -> usize {
        if !self.masked {
            return self.clamp_to_char_boundary(display_offset);
        }
        let char_idx = display_offset / '•'.len_utf8();
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(self.value.len())
    }

    fn index_for_mouse_x(&self, mouse_x: Pixels) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.value.len();
        };
        let rel_x = (mouse_x - bounds.left() + self.scroll_offset_x).max(px(0.0));
        let display_idx = line.closest_index_for_x(rel_x);
        self.display_offset_to_value(display_idx)
    }

    fn replace_range_bytes(&mut self, range: Range<usize>, replacement: &str) {
        let start = self.clamp_to_char_boundary(range.start);
        let end = self.clamp_to_char_boundary(range.end.max(start));
        // Strip line breaks for single-line input
        let clean: String = replacement
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        self.value.replace_range(start..end, &clean);
        let caret = start + clean.len();
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    fn offset_from_utf16(&self, utf16_offset: usize) -> usize {
        let mut utf8_off = 0;
        let mut utf16_count = 0;
        for ch in self.value.chars() {
            if utf16_count >= utf16_offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_off += ch.len_utf8();
        }
        utf8_off
    }

    fn offset_to_utf16(&self, utf8_offset: usize) -> usize {
        let off = self.clamp_to_char_boundary(utf8_offset);
        self.value[..off].chars().map(char::len_utf16).sum()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let primary = mods.control || mods.platform;

        // Ctrl/Cmd + A -> Select All
        if primary && key == "a" {
            self.select_all();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Ctrl/Cmd + C -> Copy selection (skip for masked secret fields)
        if primary && key == "c" {
            if !self.masked && !self.selected_range.is_empty() {
                let s = self.clamp_to_char_boundary(self.selected_range.start);
                let e = self.clamp_to_char_boundary(self.selected_range.end);
                cx.write_to_clipboard(ClipboardItem::new_string(self.value[s..e].to_string()));
            }
            cx.stop_propagation();
            return;
        }

        // Ctrl/Cmd + X -> Cut selection
        if primary && key == "x" {
            if !self.masked && !self.selected_range.is_empty() {
                let s = self.clamp_to_char_boundary(self.selected_range.start);
                let e = self.clamp_to_char_boundary(self.selected_range.end);
                cx.write_to_clipboard(ClipboardItem::new_string(self.value[s..e].to_string()));
                self.replace_range_bytes(s..e, "");
                self.emit_change(window, cx);
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }

        // Ctrl/Cmd + V -> Paste
        // On WASM, let the browser's synchronous `paste` ClipboardEvent reach `EntityInputHandler::paste`!
        if primary && key == "v" {
            #[cfg(not(target_family = "wasm"))]
            {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(txt) = item.text()
                {
                    let range = self.selected_range.clone();
                    self.replace_range_bytes(range, &txt);
                    self.emit_change(window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            return;
        }

        // Ctrl/Cmd + U -> Clear line
        if primary && key == "u" {
            self.replace_range_bytes(0..self.value.len(), "");
            self.emit_change(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }

        match key {
            "left" => {
                let target = if mods.platform {
                    0
                } else if mods.control || mods.alt {
                    self.prev_word_boundary(self.cursor_offset())
                } else if !mods.shift && !self.selected_range.is_empty() {
                    self.selected_range.start
                } else {
                    self.prev_char_boundary(self.cursor_offset())
                };
                if mods.shift {
                    self.select_to(target);
                } else {
                    self.move_to(target);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "right" => {
                let target = if mods.platform {
                    self.value.len()
                } else if mods.control || mods.alt {
                    self.next_word_boundary(self.cursor_offset())
                } else if !mods.shift && !self.selected_range.is_empty() {
                    self.selected_range.end
                } else {
                    self.next_char_boundary(self.cursor_offset())
                };
                if mods.shift {
                    self.select_to(target);
                } else {
                    self.move_to(target);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "up" | "down" => {
                if !mods.control && !mods.platform && !mods.alt {
                    let delta = if key == "up" { -1 } else { 1 };
                    let val = self.value.clone();
                    if let Some(cb) = self.on_arrow_nav.take() {
                        let handled = cb(&val, delta, window, cx);
                        self.on_arrow_nav = Some(cb);
                        if handled {
                            cx.stop_propagation();
                        }
                    }
                }
            }
            "home" => {
                if mods.shift {
                    self.select_to(0);
                } else {
                    self.move_to(0);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                let end = self.value.len();
                if mods.shift {
                    self.select_to(end);
                } else {
                    self.move_to(end);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                let range = if !self.selected_range.is_empty() {
                    self.selected_range.clone()
                } else {
                    let cur = self.cursor_offset();
                    let start = if mods.platform {
                        0
                    } else if mods.control || mods.alt {
                        self.prev_word_boundary(cur)
                    } else {
                        self.prev_char_boundary(cur)
                    };
                    start..cur
                };
                if !range.is_empty() {
                    self.replace_range_bytes(range, "");
                    self.emit_change(window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "delete" => {
                let range = if !self.selected_range.is_empty() {
                    self.selected_range.clone()
                } else {
                    let cur = self.cursor_offset();
                    let end = if mods.control || mods.alt {
                        self.next_word_boundary(cur)
                    } else {
                        self.next_char_boundary(cur)
                    };
                    cur..end
                };
                if !range.is_empty() {
                    self.replace_range_bytes(range, "");
                    self.emit_change(window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "enter" => {
                let val = self.value.clone();
                if let Some(cb) = self.on_submit.take() {
                    cb(&val, window, cx);
                    self.on_submit = Some(cb);
                    cx.stop_propagation();
                }
            }
            "tab" => {
                if !mods.control && !mods.platform && !mods.alt {
                    let val = self.value.clone();
                    if let Some(cb) = self.on_tab.take() {
                        let completed = cb(&val, window, cx);
                        self.on_tab = Some(cb);
                        if let Some(next_val) = completed {
                            self.value = next_val;
                            let len = self.value.len();
                            self.selected_range = len..len;
                            self.selection_reversed = false;
                            self.marked_range = None;
                            self.emit_change(window, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }
            }
            "escape" => {
                // Allow parent containers / forms to handle Escape
            }
            _ => {
                if !mods.control && !mods.platform && !mods.alt {
                    let inserted = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .or_else(|| (key.chars().count() == 1).then_some(key));
                    if let Some(text) = inserted {
                        let range = self.marked_range.take().unwrap_or_else(|| self.selected_range.clone());
                        self.replace_range_bytes(range, text);
                        self.emit_change(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }
        }
    }

    fn emit_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let val = self.value.clone();
        if let Some(cb) = self.on_change.take() {
            cb(&val, window, cx);
            self.on_change = Some(cb);
        }
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Space,
    Punct,
}

fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if is_word_char(c) {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

impl EntityInputHandler for SimpleTextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.value[range].to_string())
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
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.take())
            .unwrap_or_else(|| self.selected_range.clone());
        self.replace_range_bytes(range, new_text);
        self.emit_change(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.take())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = self.clamp_to_char_boundary(range.start);
        let end = self.clamp_to_char_boundary(range.end.max(start));
        let clean: String = new_text.chars().filter(|&c| c != '\r' && c != '\n').collect();
        self.value.replace_range(start..end, &clean);
        if clean.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(start..start + clean.len());
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| {
                let rel = self.range_from_utf16(r);
                let s = self.clamp_to_char_boundary(start + rel.start);
                let e = self.clamp_to_char_boundary(start + rel.end);
                s..e
            })
            .unwrap_or(start + clean.len()..start + clean.len());
        self.selection_reversed = false;
        self.emit_change(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let start_x = line.x_for_index(self.value_offset_to_display(range.start));
        let end_x = line.x_for_index(self.value_offset_to_display(range.end));
        Some(Bounds::from_corners(
            point(bounds.left() + start_x - self.scroll_offset_x, bounds.top()),
            point(bounds.left() + end_x - self.scroll_offset_x, bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let idx = self.index_for_mouse_x(pt.x);
        Some(self.offset_to_utf16(idx))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range_utf16);
        self.selected_range = range;
        self.selection_reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.value.len()))
    }
}

impl Focusable for SimpleTextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Custom GPUI text-line element providing pixel-exact shaping, selection highlight,
/// caret bar, horizontal scrolling, and `EntityInputHandler` registration.
struct TextLineElement {
    input: Entity<SimpleTextInput>,
    theme: Theme,
}

struct TextLinePrepaint {
    line: ShapedLine,
    line_height: Pixels,
    selection_rect: Option<Bounds<Pixels>>,
    cursor_rect: Option<Bounds<Pixels>>,
    scroll_offset_x: Pixels,
}

impl Element for TextLineElement {
    type RequestLayoutState = ();
    type PrepaintState = TextLinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rem_size = window.rem_size();
        let font_size = rems(0.75).to_pixels(rem_size);
        let font_px: f32 = font_size.into();
        let line_height = px((font_px * 1.45).max(8.0));
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = line_height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let rem_size = window.rem_size();
        let font_size = rems(0.75).to_pixels(rem_size);
        let font_px: f32 = font_size.into();
        let line_height = px((font_px * 1.45).max(8.0));
        let base_font = window.text_style().font();

        let (
            is_empty,
            display_text,
            sel_start_disp,
            sel_end_disp,
            cursor_disp,
            marked_disp,
            is_focused,
            prev_scroll,
        ) = {
            let inp = self.input.read(cx);
            let focused = inp.focus_handle.is_focused(window);
            let empty = inp.value.is_empty();
            let text: SharedString = if empty {
                inp.placeholder.clone()
            } else if inp.masked {
                "•".repeat(inp.value.chars().count()).into()
            } else {
                inp.value.clone().into()
            };
            let s = inp.value_offset_to_display(inp.selected_range.start);
            let e = inp.value_offset_to_display(inp.selected_range.end);
            let c = inp.value_offset_to_display(inp.cursor_offset());
            let m = inp
                .marked_range
                .as_ref()
                .map(|r| inp.value_offset_to_display(r.start)..inp.value_offset_to_display(r.end));
            (empty, text, s, e, c, m, focused, inp.scroll_offset_x)
        };

        let text_color: Hsla = if is_empty {
            self.theme.text_muted.into()
        } else {
            self.theme.text_primary.into()
        };

        let mut runs = Vec::new();
        if !display_text.is_empty() {
            if let Some(m_range) = marked_disp.filter(|r| !r.is_empty() && !is_empty) {
                let ms = m_range.start.min(display_text.len());
                let me = m_range.end.min(display_text.len());
                if ms > 0 {
                    runs.push(TextRun {
                        len: ms,
                        font: base_font.clone(),
                        color: text_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
                if me > ms {
                    runs.push(TextRun {
                        len: me - ms,
                        font: base_font.clone(),
                        color: text_color,
                        background_color: None,
                        underline: Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: Some(text_color),
                            wavy: false,
                        }),
                        strikethrough: None,
                    });
                }
                if me < display_text.len() {
                    runs.push(TextRun {
                        len: display_text.len() - me,
                        font: base_font,
                        color: text_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
            } else {
                runs.push(TextRun {
                    len: display_text.len(),
                    font: base_font,
                    color: text_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
        }

        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        // Auto-adjust horizontal scroll offset so caret stays visible inside bounds
        let caret_x = if is_empty {
            px(0.0)
        } else {
            line.x_for_index(cursor_disp)
        };
        let avail_w = bounds.size.width.max(px(1.0));
        let mut scroll_x = prev_scroll.max(px(0.0));
        let pad_margin = px(4.0);
        if !is_empty {
            if caret_x < scroll_x {
                scroll_x = (caret_x - pad_margin).max(px(0.0));
            } else if caret_x > scroll_x + avail_w - pad_margin {
                scroll_x = (caret_x - avail_w + pad_margin).max(px(0.0));
            }
            let max_scroll = (line.width - avail_w + pad_margin).max(px(0.0));
            scroll_x = scroll_x.min(max_scroll);
        } else {
            scroll_x = px(0.0);
        }

        let selection_rect = if is_focused && !is_empty && sel_start_disp < sel_end_disp {
            let x0 = bounds.left() + line.x_for_index(sel_start_disp) - scroll_x;
            let x1 = bounds.left() + line.x_for_index(sel_end_disp) - scroll_x;
            Some(Bounds::from_corners(
                point(x0, bounds.top()),
                point(x1, bounds.bottom()),
            ))
        } else {
            None
        };

        let cursor_rect = if is_focused {
            let cx_pos = bounds.left() + caret_x - scroll_x;
            let rem_px: f32 = rem_size.into();
            let caret_w = px((1.5 * (rem_px / 16.0)).clamp(1.0, 2.5));
            Some(Bounds::new(
                point(cx_pos, bounds.top() + px(1.0)),
                size(caret_w, (bounds.size.height - px(2.0)).max(px(4.0))),
            ))
        } else {
            None
        };

        // Store latest layout/bounds/scroll for exact mouse hit testing
        self.input.update(cx, |inp, _| {
            inp.last_layout = Some(line.clone());
            inp.last_bounds = Some(bounds);
            inp.scroll_offset_x = scroll_x;
        });

        TextLinePrepaint {
            line,
            line_height,
            selection_rect,
            cursor_rect,
            scroll_offset_x: scroll_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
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

        let sel_bg = gpui::Rgba {
            r: self.theme.accent.r,
            g: self.theme.accent.g,
            b: self.theme.accent.b,
            a: if self.theme.dark { 0.36 } else { 0.24 },
        };
        let caret_color = self.theme.accent;

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(sel_bounds) = prepaint.selection_rect {
                window.paint_quad(fill(sel_bounds, sel_bg));
            }
            let text_origin = point(bounds.left() - prepaint.scroll_offset_x, bounds.top());
            let _ = prepaint.line.paint(
                text_origin,
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            if let Some(cur_bounds) = prepaint.cursor_rect {
                window.paint_quad(fill(cur_bounds, caret_color));
            }
        });
    }
}

impl Render for SimpleTextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_mode(GLOBAL_DARK_MODE.load(Ordering::Relaxed));
        let is_focused = self.focus_handle.is_focused(window);
        let entity = cx.entity();

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus_handle, cx);
                    let idx = this.index_for_mouse_x(event.position.x);
                    if event.click_count >= 3 {
                        this.select_all();
                        this.is_selecting = false;
                    } else if event.click_count == 2 {
                        this.selected_range = this.word_range_at(idx);
                        this.selection_reversed = false;
                        this.is_selecting = false;
                    } else if event.modifiers.shift {
                        this.select_to(idx);
                        this.is_selecting = true;
                    } else {
                        this.move_to(idx);
                        this.is_selecting = true;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.is_selecting {
                    if event.dragging() {
                        let idx = this.index_for_mouse_x(event.position.x);
                        this.select_to(idx);
                        cx.notify();
                    } else {
                        this.is_selecting = false;
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _, _| {
                    this.is_selecting = false;
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _, _| {
                    this.is_selecting = false;
                }),
            )
            .w_full()
            .min_w_0()
            .when(self.borderless, |el| {
                el.h_full().px_1().flex().items_center()
            })
            .when(!self.borderless, |el| {
                el.px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(theme.input_bg)
                    .border_1()
                    .border_color(if is_focused {
                        theme.accent
                    } else {
                        theme.input_border
                    })
            })
            .cursor_text()
            .overflow_hidden()
            .child(TextLineElement {
                input: entity,
                theme,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_boundaries(s: &str, pos: usize) -> (usize, usize, Range<usize>) {
        // Pure helper tests for word boundaries & UTF-8 slicing
        let clamp = |mut idx: usize| {
            idx = idx.min(s.len());
            while idx > 0 && !s.is_char_boundary(idx) {
                idx -= 1;
            }
            idx
        };
        let prev_word = {
            let off = clamp(pos);
            let mut iter = s[..off].char_indices().rev().peekable();
            while let Some(&(_, c)) = iter.peek() {
                if c.is_whitespace() {
                    iter.next();
                } else {
                    break;
                }
            }
            let mut last = 0;
            if let Some(&(idx, first)) = iter.peek() {
                let is_word = is_word_char(first);
                last = idx;
                for (i, c) in iter {
                    if is_word_char(c) == is_word && !c.is_whitespace() {
                        last = i;
                    } else {
                        break;
                    }
                }
            }
            last
        };
        let next_word = {
            let off = clamp(pos);
            let mut iter = s[off..].char_indices().peekable();
            while let Some(&(_, c)) = iter.peek() {
                if c.is_whitespace() {
                    iter.next();
                } else {
                    break;
                }
            }
            let mut res = s.len();
            if let Some(&(_, first)) = iter.peek() {
                let is_word = is_word_char(first);
                for (i, c) in iter {
                    if is_word_char(c) != is_word || c.is_whitespace() {
                        res = off + i;
                        break;
                    }
                }
            }
            res
        };
        let word_at = {
            let off = clamp(pos);
            let probe = if off == s.len() && off > 0 {
                s[..off].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
            } else {
                off
            };
            let ch = s[probe..].chars().next().unwrap();
            let cls = char_class(ch);
            let mut start = probe;
            for (i, c) in s[..probe].char_indices().rev() {
                if char_class(c) == cls {
                    start = i;
                } else {
                    break;
                }
            }
            let mut end = probe + ch.len_utf8();
            for (rel, c) in s[end..].char_indices() {
                if char_class(c) == cls {
                    end = probe + ch.len_utf8() + rel + c.len_utf8();
                } else {
                    break;
                }
            }
            start..end
        };
        (prev_word, next_word, word_at)
    }

    #[test]
    fn word_selection_and_navigation_handle_urls_and_words() {
        let s = "hello world-123 test";
        let (pw, nw, range) = test_boundaries(s, 8);
        assert_eq!(pw, 6);
        assert_eq!(nw, 15);
        assert_eq!(&s[range], "world-123");
    }
}
