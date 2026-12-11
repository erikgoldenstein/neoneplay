use gpui::{
    AnimationExt, Context, InteractiveElement, ParentElement, Styled, Window, div, prelude::*, px,
    rgb,
};
use neoneplay_core::{CanvasPoint, jsonld::is_valid_http_url};

use crate::NeonePlayApp;
use crate::state::MenuTab;
use crate::theme::{lerp_rgba, transition_200ms};

impl NeonePlayApp {
    /// 1-to-1 top Header bar matching `src/components/Header/Header.js` + `Searchbar.js`.
    pub fn render_header(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let search_text = self.search_input.read(cx).text().to_string();
        let is_uri = is_valid_http_url(search_text.trim());
        let selected_count = self.hub.selected_nodes.len();
        let ont_count = self.ontology.active_sources.len();
        let live_watch = self.hub.live_watch_enabled;
        let history_count = self.hub.history_feed.len();

        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(74.0))
            .bg(theme.header_bg)
            .border_b_1()
            .border_color(theme.card_border)
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            // Left pill Logo badge
            .child(
                div()
                    .h(px(52.0))
                    .px_4()
                    .bg(theme.pill_bg)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(28.0))
                            .rounded_full()
                            .bg(theme.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(0xffffff))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_sm()
                            .child("1R"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .child("NE:ONE Play"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "{} · {} ont.",
                                        if self.ontology.release_id.is_empty() {
                                            "2026-07"
                                        } else {
                                            &self.ontology.release_id
                                        },
                                        ont_count
                                    )),
                            ),
                    ),
            )
            // Centered pill Searchbar
            .child(
                div()
                    .flex_1()
                    .max_w(px(640.0))
                    .h(px(48.0))
                    .px_3()
                    .rounded_full()
                    .bg(theme.input_bg)
                    .border_1()
                    .border_color(if self.add_node_mode {
                        theme.accent_hover
                    } else {
                        theme.card_border
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.search_input.clone()))
                    .when(is_uri, |el| {
                        let uri = search_text.trim().to_string();
                        el.child(
                            div()
                                .id("search-add-btn")
                                .cursor_pointer()
                                .px_4()
                                .py_1p5()
                                .rounded_full()
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .text_color(rgb(0xffffff))
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    // Place immediately if shift held, or enter click-to-place mode
                                    let pos = CanvasPoint {
                                        x: (200.0 - this.viewport.x) / this.viewport.zoom
                                            + (this.nodes.len() as f32) * 32.0,
                                        y: (160.0 - this.viewport.y) / this.viewport.zoom
                                            + (this.nodes.len() as f32) * 24.0,
                                    };
                                    this.add_and_fetch_lo(uri.clone(), pos, cx);
                                    this.search_input.update(cx, |inp, cx| inp.set_value("", cx));
                                    this.add_node_mode = false;
                                }))
                                .child("Add"),
                        )
                    })
                    .when(is_uri, |el| {
                        el.child(
                            div()
                                .id("search-place-btn")
                                .cursor_pointer()
                                .px_2p5()
                                .py_1p5()
                                .rounded_full()
                                .bg(if self.add_node_mode {
                                    theme.accent_hover
                                } else {
                                    theme.pill_bg
                                })
                                .text_color(if self.add_node_mode {
                                    rgb(0xffffff)
                                } else {
                                    theme.text_secondary
                                })
                                .text_xs()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.add_node_mode = !this.add_node_mode;
                                    cx.notify();
                                }))
                                .child(if self.add_node_mode { "Click canvas..." } else { "Place" }),
                        )
                    }),
            )
            // Right pill Icon Tray (1-to-1 circular violet buttons)
            .child(
                div()
                    .h(px(52.0))
                    .px_3()
                    .bg(theme.pill_bg)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    // Bulk Events shortcut when >1 card selected
                    .when(selected_count > 1, |el| {
                        el.child(
                            div()
                                .id("btn-bulk-events")
                                .cursor_pointer()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .bg(theme.accent_hover)
                                .text_color(rgb(0xffffff))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_menu(MenuTab::Events, cx);
                                }))
                                .child(format!("Bulk Event ({selected_count})")),
                        )
                    })
                    // Live Watch Toggle (smooth 200ms color + border + text transition)
                    .child({
                        let watch_seq = self.watch_anim_seq;
                        let from_bg = if live_watch { theme.card_bg } else { theme.success };
                        let to_bg = if live_watch { theme.success } else { theme.card_bg };
                        let from_border = if live_watch {
                            theme.card_border
                        } else {
                            theme.success
                        };
                        let to_border = if live_watch {
                            theme.success
                        } else {
                            theme.card_border
                        };
                        let from_text = if live_watch {
                            theme.text_secondary
                        } else {
                            rgb(0xffffff)
                        };
                        let to_text = if live_watch {
                            rgb(0xffffff)
                        } else {
                            theme.text_secondary
                        };

                        div()
                            .id("btn-live-watch")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .border_1()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_live_watch(cx);
                            }))
                            .child(if live_watch { "● Live" } else { "○ Watch" })
                            .with_animation(
                                gpui::ElementId::Name(format!("watch-anim-{watch_seq}").into()),
                                transition_200ms(),
                                move |el, t| {
                                    let p = if watch_seq == 0 { 1.0 } else { t };
                                    el.bg(lerp_rgba(from_bg, to_bg, p))
                                        .border_color(lerp_rgba(from_border, to_border, p))
                                        .text_color(lerp_rgba(from_text, to_text, p))
                                },
                            )
                    })
                    // Create Logistics Object (+)
                    .child(self.header_circle_button(
                        "btn-add-lo",
                        "+",
                        self.active_menu == Some(MenuTab::Create),
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::Create, cx);
                        }),
                    ))
                    // History & Live Changes (H)
                    .child(self.header_circle_button(
                        "btn-history",
                        if history_count > 0 { "H*" } else { "H" },
                        self.active_menu == Some(MenuTab::History),
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::History, cx);
                        }),
                    ))
                    // Unified Menu / Settings (Gear)
                    .child(self.header_circle_button(
                        "btn-server-mgr",
                        "⚙",
                        self.active_menu.is_some()
                            && self.active_menu != Some(MenuTab::Create)
                            && self.active_menu != Some(MenuTab::History),
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::Servers, cx);
                        }),
                    ))
                    // Dark / Light Mode Switch
                    .child(self.header_circle_button(
                        "btn-theme",
                        if self.config.dark_mode { "☀" } else { "☾" },
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_theme(cx);
                        }),
                    )),
            )
    }

    fn header_circle_button(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let theme = self.theme();
        div()
            .id(id)
            .cursor_pointer()
            .size(px(36.0))
            .rounded_full()
            .bg(if active {
                theme.accent_hover
            } else {
                theme.accent
            })
            .hover(|s| s.bg(theme.accent_hover))
            .text_color(rgb(0xffffff))
            .text_sm()
            .font_weight(gpui::FontWeight::BOLD)
            .flex()
            .items_center()
            .justify_center()
            .on_click(on_click)
            .child(label)
    }
}
