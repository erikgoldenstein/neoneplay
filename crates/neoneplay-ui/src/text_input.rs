use gpui::{
    Context, FocusHandle, Focusable, KeyDownEvent, Render, Rgba, SharedString, Window, div,
    prelude::*,
};

/// Lightweight, cross-platform (native + WASM) single-line GPUI text input.
pub struct SimpleTextInput {
    pub value: String,
    pub placeholder: SharedString,
    pub masked: bool,
    pub focus_handle: FocusHandle,
    pub on_submit: Option<Box<dyn Fn(&str, &mut Window, &mut Context<Self>) + 'static>>,
    pub on_change: Option<Box<dyn Fn(&str, &mut Window, &mut Context<Self>) + 'static>>,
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
            focus_handle: cx.focus_handle(),
            on_submit: None,
            on_change: None,
        }
    }

    pub fn with_value(mut self, val: impl Into<String>) -> Self {
        self.value = val.into();
        self
    }

    pub fn set_value(&mut self, val: impl Into<String>, cx: &mut Context<Self>) {
        self.value = val.into();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;

        if (mods.control || mods.platform) && key == "v" {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(txt) = item.text() {
                    self.value.push_str(txt.trim_end_matches(&['\r', '\n'][..]));
                    self.emit_change(window, cx);
                    cx.notify();
                }
            }
            return;
        }
        if (mods.control || mods.platform) && key == "a" {
            return;
        }
        if (mods.control || mods.platform) && key == "u" {
            self.value.clear();
            self.emit_change(window, cx);
            cx.notify();
            return;
        }

        match key {
            "backspace" => {
                self.value.pop();
                self.emit_change(window, cx);
                cx.notify();
            }
            "enter" => {
                let val = self.value.clone();
                if let Some(cb) = self.on_submit.take() {
                    cb(&val, window, cx);
                    self.on_submit = Some(cb);
                }
            }
            _ => {
                if !mods.control && !mods.platform && !mods.alt {
                    if let Some(ref kc) = event.keystroke.key_char {
                        self.value.push_str(kc);
                        self.emit_change(window, cx);
                        cx.notify();
                    } else if key.len() == 1 {
                        self.value.push_str(key);
                        self.emit_change(window, cx);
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

    pub fn render_styled(
        &self,
        bg: Rgba,
        border: Rgba,
        focused_border: Rgba,
        text_color: Rgba,
        placeholder_color: Rgba,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);
        let display: SharedString = if self.value.is_empty() {
            self.placeholder.clone()
        } else if self.masked {
            "•".repeat(self.value.chars().count().min(32)).into()
        } else {
            self.value.clone().into()
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .w_full()
            .px_3()
            .py_1p5()
            .rounded_xl()
            .bg(bg)
            .border_1()
            .border_color(if is_focused { focused_border } else { border })
            .text_sm()
            .text_color(if self.value.is_empty() {
                placeholder_color
            } else {
                text_color
            })
            .cursor_text()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(if is_focused && !self.value.is_empty() {
                format!("{display}|")
            } else {
                display.to_string()
            })
    }
}

impl Focusable for SimpleTextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SimpleTextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_styled(
            gpui::rgb(0xffffff),
            gpui::rgb(0x94a3b8),
            gpui::rgb(0x8b5cf6),
            gpui::rgb(0x1e293b),
            gpui::rgb(0x94a3b8),
            window,
            cx,
        )
    }
}
