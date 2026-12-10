use gpui::{
    AnimationExt, AnyElement, ClickEvent, Div, ElementId, InteractiveElement, ParentElement, Rgba,
    SharedString, Styled, Window, div, prelude::*, px, rgb, rgba,
};

use crate::theme::{Theme, transition_200ms};

/// shadcn/ui Button variants adapted to NE:ONE Play's Slate + Violet theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Outline,
    Destructive,
    Success,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeVariant {
    Default,
    Secondary,
    Accent,
    Success,
    Warning,
    Destructive,
    Outline,
}

/// Crisp shadcn/ui Card container (`rounded-xl border bg-card shadow-sm`).
pub fn card(theme: Theme) -> Div {
    div()
        .w_full()
        .p_4()
        .rounded_xl()
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.card_border)
        .shadow_sm()
        .flex()
        .flex_col()
        .gap_3()
}

/// Muted inner surface (`rounded-lg bg-muted/60 border`).
pub fn muted_box(theme: Theme) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded_lg()
        .bg(theme.pill_bg)
        .border_1()
        .border_color(theme.card_border)
        .flex()
        .flex_col()
        .gap_2()
}

/// shadcn/ui Section Header: title + muted subtitle.
pub fn section_header(
    theme: Theme,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(description.into()),
        )
}

/// shadcn/ui Form Field wrapper: label above input.
pub fn field(
    theme: Theme,
    label: impl Into<SharedString>,
    input: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child(label.into()),
        )
        .child(input)
}

/// shadcn/ui Button primitive.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let (bg, hover_bg, text, border): (Rgba, Rgba, Rgba, Rgba) = match variant {
        ButtonVariant::Primary => (
            theme.accent_hover,
            theme.accent,
            rgb(0xffffff),
            theme.accent_hover,
        ),
        ButtonVariant::Secondary => (
            theme.pill_bg,
            theme.card_border,
            theme.text_primary,
            theme.card_border,
        ),
        ButtonVariant::Outline => (
            theme.card_bg,
            theme.pill_bg,
            theme.text_primary,
            theme.card_border,
        ),
        ButtonVariant::Destructive => (
            theme.danger,
            rgb(0xdc2626),
            rgb(0xffffff),
            theme.danger,
        ),
        ButtonVariant::Success => (
            theme.success,
            rgb(0x16a34a),
            rgb(0xffffff),
            theme.success,
        ),
        ButtonVariant::Ghost => (
            rgba(0x00000000),
            theme.pill_bg,
            theme.text_secondary,
            rgba(0x00000000),
        ),
    };

    div()
        .id(id.into())
        .cursor_pointer()
        .px_3()
        .py_1p5()
        .rounded_lg()
        .bg(bg)
        .hover(move |s| s.bg(hover_bg))
        .border_1()
        .border_color(border)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text)
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .on_click(on_click)
        .child(label.into())
}

/// shadcn/ui Badge primitive.
pub fn badge(
    label: impl Into<SharedString>,
    variant: BadgeVariant,
    theme: Theme,
) -> Div {
    let (bg, text, border) = match variant {
        BadgeVariant::Default => (theme.text_primary, theme.card_bg, theme.text_primary),
        BadgeVariant::Secondary => (theme.pill_bg, theme.text_secondary, theme.card_border),
        BadgeVariant::Accent => (
            if theme.dark {
                rgba(0x8b5cf633)
            } else {
                rgba(0x7c3aed1a)
            },
            theme.accent_hover,
            rgba(0x8b5cf655),
        ),
        BadgeVariant::Success => (rgba(0x22c55e22), theme.success, rgba(0x22c55e55)),
        BadgeVariant::Warning => (rgba(0xf59e0b22), theme.warning, rgba(0xf59e0b55)),
        BadgeVariant::Destructive => (rgba(0xef444422), theme.danger, rgba(0xef444455)),
        BadgeVariant::Outline => (rgba(0x00000000), theme.text_secondary, theme.card_border),
    };

    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text)
        .whitespace_nowrap()
        .child(label.into())
}

/// shadcn/ui Toggle Switch row (`Label` + smooth 200ms pill switch).
pub fn switch_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let elem_id: ElementId = id.into();
    let anim_id = gpui::ElementId::Name(format!("sw-{elem_id}-{checked}").into());
    div()
        .id(elem_id)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .on_click(on_click)
        .child(
            div()
                .relative()
                .w(px(34.0))
                .h(px(20.0))
                .rounded_full()
                .bg(if checked {
                    theme.accent
                } else {
                    theme.card_border
                })
                .child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .size(px(16.0))
                        .rounded_full()
                        .bg(rgb(0xffffff))
                        .shadow_sm()
                        .with_animation(anim_id, transition_200ms(), move |thumb, t| {
                            let x = if checked {
                                2.0 + 14.0 * t
                            } else {
                                16.0 - 14.0 * t
                            };
                            thumb.left(px(x))
                        }),
                ),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(label.into()),
        )
}

/// shadcn/ui Segmented TabsList container.
pub fn tabs_list(theme: Theme, children: Vec<AnyElement>) -> Div {
    div()
        .p_1()
        .rounded_lg()
        .bg(theme.pill_bg)
        .border_1()
        .border_color(theme.card_border)
        .flex()
        .items_center()
        .gap_1()
        .children(children)
}

/// shadcn/ui TabsTrigger button inside a `tabs_list`.
pub fn tab_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(if active {
            theme.card_bg
        } else {
            rgba(0x00000000)
        })
        .when(active, |el| {
            el.shadow_sm()
                .border_1()
                .border_color(theme.card_border)
        })
        .text_xs()
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if active {
            theme.text_primary
        } else {
            theme.text_muted
        })
        .hover(|s| s.text_color(theme.text_primary))
        .on_click(on_click)
        .child(label.into())
        .into_any_element()
}

/// shadcn/ui Separator line.
pub fn separator(theme: Theme) -> Div {
    div().w_full().h(px(1.0)).bg(theme.card_border)
}

/// Clean empty-state callout box.
pub fn empty_state(
    theme: Theme,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
) -> Div {
    div()
        .w_full()
        .py_6()
        .px_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.card_border)
        .bg(theme.pill_bg)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(subtitle.into()),
        )
}
