use gpui::{
    AnimationExt, AnyElement, ClickEvent, Div, ElementId, InteractiveElement, ParentElement, Rgba,
    SharedString, Styled, Window, div, prelude::*, px, rgb, rgba,
};

use crate::theme::{Theme, transition_200ms};

/// Refactoring UI ranked action variants (§2.8):
/// - `Primary`: strictly ONE per screen/tab (solid brand accent).
/// - `Secondary` / `Outline`: supporting actions (e.g. Discover, SSO Login, Cancel).
/// - `Destructive`: de-emphasized subtle rose text/outline (§2.8.1) so row-level deletes never shout louder than the primary action.
/// - `Chip { active }`: selectable option chips (class pickers, ontology versions) that never compete with the primary CTA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Outline,
    Destructive,
    Success,
    Ghost,
    Chip { active: bool },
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

/// Clean shadcn/ui Card container inside dialogs: crisp surface + 1px hairline border,
/// NO redundant inner shadow (§8.5.1) and generous padding obeying Law 5 (§3.6).
pub fn card(theme: Theme) -> Div {
    div()
        .w_full()
        .p_5()
        .rounded_xl()
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.card_border)
        .flex()
        .flex_col()
        .gap_4()
}

/// Muted inner row/group container: uses background contrast WITHOUT redundant borders (§8.5.2).
pub fn muted_box(theme: Theme) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded_lg()
        .bg(theme.pill_bg)
        .flex()
        .flex_col()
        .gap_2()
}

/// Section Header: semibold title + muted subtitle constrained to ~65ch measure (§4.3).
pub fn section_header(
    theme: Theme,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(520.0))
                .text_xs()
                .text_color(theme.text_muted)
                .child(description.into()),
        )
}

/// Form Field wrapper: tight `gap_1` (4px) between label & input so outer > inner (§3.6).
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

/// Ranked shadcn/ui Button primitive (§2.8 & §2.8.1).
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let (bg, hover_bg, text, border): (Rgba, Rgba, Rgba, Rgba) = match variant {
        ButtonVariant::Primary => (theme.accent, theme.accent_hover, rgb(0xffffff), theme.accent),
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
        // §2.8.1: Destructive actions are de-emphasized (subtle outline/tint), never loud primary blocks
        ButtonVariant::Destructive => (
            theme.danger_soft,
            theme.danger,
            theme.danger_text,
            theme.danger_soft,
        ),
        ButtonVariant::Success => (
            theme.success_soft,
            theme.success,
            theme.success_text,
            theme.success_soft,
        ),
        ButtonVariant::Ghost => (
            rgba(0x00000000),
            theme.pill_bg,
            theme.text_secondary,
            rgba(0x00000000),
        ),
        ButtonVariant::Chip { active: true } => (
            theme.accent_soft,
            theme.accent_soft,
            theme.accent_text,
            theme.accent_border,
        ),
        ButtonVariant::Chip { active: false } => (
            theme.card_bg,
            theme.pill_bg,
            theme.text_secondary,
            theme.card_border,
        ),
    };

    let hover_text = match variant {
        ButtonVariant::Destructive | ButtonVariant::Success => rgb(0xffffff),
        _ => text,
    };

    div()
        .id(id.into())
        .cursor_pointer()
        .px_3()
        .py_1p5()
        .rounded_lg()
        .bg(bg)
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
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

/// WCAG AA+ semantic Badge primitive (§5.6 — dedicated high-contrast text per mode).
pub fn badge(
    label: impl Into<SharedString>,
    variant: BadgeVariant,
    theme: Theme,
) -> Div {
    let (bg, text, border) = match variant {
        BadgeVariant::Default => (theme.text_primary, theme.card_bg, theme.text_primary),
        BadgeVariant::Secondary => (theme.pill_bg, theme.text_secondary, theme.card_border),
        BadgeVariant::Accent => (theme.accent_soft, theme.accent_text, theme.accent_border),
        BadgeVariant::Success => (theme.success_soft, theme.success_text, theme.success_soft),
        BadgeVariant::Warning => (theme.warning_soft, theme.warning_text, theme.warning_soft),
        BadgeVariant::Destructive => (theme.danger_soft, theme.danger_text, theme.danger_soft),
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

/// Toggle Switch row (`Label` + smooth 200ms pill switch).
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

/// Segmented TabsList container (muted well, no redundant border).
pub fn tabs_list(theme: Theme, children: Vec<AnyElement>) -> Div {
    div()
        .p_1()
        .rounded_lg()
        .bg(theme.pill_bg)
        .flex()
        .items_center()
        .gap_1()
        .children(children)
}

/// TabsTrigger button inside a `tabs_list`.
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
        .when(active, |el| el.shadow_sm())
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

/// Hairline separator.
pub fn separator(theme: Theme) -> Div {
    div().w_full().h(px(1.0)).bg(theme.card_border)
}

/// Clean empty-state callout box (§8.4) with constrained measure (§4.3).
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
                .max_w(px(420.0))
                .text_xs()
                .text_color(theme.text_muted)
                .child(subtitle.into()),
        )
}
