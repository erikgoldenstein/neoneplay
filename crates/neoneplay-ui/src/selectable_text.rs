use std::cell::RefCell;
use std::ops::Range;

use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Element, ElementId, GlobalElementId, HighlightStyle,
    Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, SharedString, StyledText, Window, rgba,
};

#[derive(Debug, Clone)]
struct ActiveTextSelection {
    id: String,
    text: String,
    anchor: usize,
    head: usize,
    dragging: bool,
}

impl ActiveTextSelection {
    fn range(&self) -> Range<usize> {
        let len = self.text.len();
        let a = clamp_char_boundary(&self.text, self.anchor.min(len));
        let b = clamp_char_boundary(&self.text, self.head.min(len));
        if a <= b { a..b } else { b..a }
    }
}

thread_local! {
    static ACTIVE_SELECTION: RefCell<Option<ActiveTextSelection>> = const { RefCell::new(None) };
}

/// Return the currently selected text slice (if non-empty) for `Ctrl+C` / `Cmd+C`.
pub fn selected_text() -> Option<String> {
    ACTIVE_SELECTION.with(|cell| {
        let sel = cell.borrow();
        let sel = sel.as_ref()?;
        let range = sel.range();
        if range.is_empty() {
            None
        } else {
            Some(sel.text[range].to_string())
        }
    })
}

/// Clear any active text selection across the app (e.g. on Escape or canvas background click).
pub fn clear_selection() -> bool {
    ACTIVE_SELECTION.with(|cell| cell.borrow_mut().take().is_some())
}

fn clamp_char_boundary(text: &str, mut idx: usize) -> usize {
    idx = idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' || c == '-' {
        1
    } else {
        2
    }
}

fn word_range_at(text: &str, offset: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let off = clamp_char_boundary(text, offset);
    let probe = if off == text.len() {
        text[..off].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
    } else {
        off
    };
    let Some(ch) = text[probe..].chars().next() else {
        return 0..0;
    };
    let cls = char_class(ch);
    let mut start = probe;
    for (i, c) in text[..probe].char_indices().rev() {
        if char_class(c) == cls {
            start = i;
        } else {
            break;
        }
    }
    let mut end = probe + ch.len_utf8();
    for (rel, c) in text[end..].char_indices() {
        if char_class(c) == cls {
            end = probe + ch.len_utf8() + rel + c.len_utf8();
        } else {
            break;
        }
    }
    start..end
}

/// Lightweight, zoom-aware selectable text element wrapping GPUI's `StyledText`.
/// Supports click-drag selection, double-click word selection, triple-click select-all,
/// native I-beam cursor, and `Ctrl+C`/`Cmd+C` clipboard copy without breaking surrounding controls.
pub struct SelectableText {
    id_key: String,
    element_id: ElementId,
    raw_text: String,
    styled: StyledText,
}

impl SelectableText {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        let id_key = id.into();
        let raw_text = text.into();
        let element_id = ElementId::Name(format!("seltxt-{id_key}").into());

        let highlight_range = ACTIVE_SELECTION.with(|cell| {
            let sel = cell.borrow();
            sel.as_ref()
                .filter(|s| s.id == id_key && s.text == raw_text)
                .map(|s| s.range())
                .filter(|r| !r.is_empty())
        });

        let shared: SharedString = raw_text.clone().into();
        let styled = if let Some(range) = highlight_range {
            StyledText::new(shared).with_highlights(vec![(
                range,
                HighlightStyle {
                    background_color: Some(rgba(0x7c3aed55).into()),
                    ..Default::default()
                },
            )])
        } else {
            StyledText::new(shared)
        };

        Self {
            id_key,
            element_id,
            raw_text,
            styled,
        }
    }
}

/// Convenience constructor for a selectable text element.
pub fn selectable_text(id: impl Into<String>, text: impl Into<String>) -> SelectableText {
    SelectableText::new(id, text)
}

impl Element for SelectableText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.element_id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(None, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(None, inspector_id, bounds, state, window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.styled
            .paint(None, inspector_id, bounds, state, &mut (), window, cx);

        if hitbox.is_hovered(window) {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }

        let text_layout = self.styled.layout().clone();
        let id_down = self.id_key.clone();
        let text_down = self.raw_text.clone();
        let hitbox_down = hitbox.clone();
        let layout_down = text_layout.clone();

        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox_down.is_hovered(window)
            {
                return;
            }
            let raw_ix = match layout_down.index_for_position(event.position) {
                Ok(ix) | Err(ix) => ix,
            };
            let ix = clamp_char_boundary(&text_down, raw_ix);
            ACTIVE_SELECTION.with(|cell| {
                let (anchor, head, dragging) = if event.click_count >= 3 {
                    (0, text_down.len(), false)
                } else if event.click_count == 2 {
                    let wr = word_range_at(&text_down, ix);
                    (wr.start, wr.end, false)
                } else if event.modifiers.shift {
                    let prev_anchor = cell
                        .borrow()
                        .as_ref()
                        .filter(|s| s.id == id_down && s.text == text_down)
                        .map(|s| s.anchor)
                        .unwrap_or(ix);
                    (prev_anchor, ix, true)
                } else {
                    (ix, ix, true)
                };
                *cell.borrow_mut() = Some(ActiveTextSelection {
                    id: id_down.clone(),
                    text: text_down.clone(),
                    anchor,
                    head,
                    dragging,
                });
            });
            cx.stop_propagation();
            window.refresh();
        });

        let is_dragging_this = ACTIVE_SELECTION.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|s| s.id == self.id_key && s.dragging)
        });

        if is_dragging_this {
            let id_move = self.id_key.clone();
            let layout_move = text_layout.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let raw_ix = match layout_move.index_for_position(event.position) {
                    Ok(ix) | Err(ix) => ix,
                };
                let mut changed = false;
                ACTIVE_SELECTION.with(|cell| {
                    if let Some(sel) = cell.borrow_mut().as_mut()
                        && sel.id == id_move
                        && sel.dragging
                    {
                        let ix = clamp_char_boundary(&sel.text, raw_ix);
                        if sel.head != ix {
                            sel.head = ix;
                            changed = true;
                        }
                    }
                });
                if changed {
                    cx.stop_propagation();
                    window.refresh();
                }
            });

            let id_up = self.id_key.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                    return;
                }
                ACTIVE_SELECTION.with(|cell| {
                    if let Some(sel) = cell.borrow_mut().as_mut()
                        && sel.id == id_up
                        && sel.dragging
                    {
                        sel.dragging = false;
                    }
                });
                window.refresh();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_selection_and_active_selection_slice_work() {
        let s = "Cold-chain Pharma Vaccine";
        let r = word_range_at(s, 13);
        assert_eq!(&s[r], "Pharma");

        ACTIVE_SELECTION.with(|cell| {
            *cell.borrow_mut() = Some(ActiveTextSelection {
                id: "t1".into(),
                text: s.into(),
                anchor: 11,
                head: 17,
                dragging: false,
            });
        });
        assert_eq!(selected_text().as_deref(), Some("Pharma"));
        assert!(clear_selection());
        assert_eq!(selected_text(), None);
    }
}
