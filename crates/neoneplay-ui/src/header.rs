use gpui::{
    AnimationExt, Context, InteractiveElement, MouseButton, ParentElement, Styled, Window, div,
    prelude::*, px, rgb,
};
use neoneplay_core::{CanvasPoint, jsonld::is_valid_http_url};

use crate::NeonePlayApp;
use crate::icons::{Icon, icon_px};
use crate::state::{MenuTab, matching_slash_commands, resolve_slash_command};
use crate::theme::{lerp_rgba, transition_smooth_240ms};

impl NeonePlayApp {
    /// Top floating Header bar with brand pill, URI search/add bar, smooth Live Watch switch,
    /// and cleanly ranked action buttons (Refactoring UI Law 8: single primary `+` CTA).
    pub fn render_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let search_input_ref = self.search_input.read(cx);
        let search_text = search_input_ref.text().to_string();
        let search_focused = search_input_ref.focus_handle.is_focused(window);
        let trimmed_search = search_text.trim();
        let is_uri = is_valid_http_url(trimmed_search);
        let is_command = trimmed_search.starts_with('/');
        let is_text_search = !trimmed_search.is_empty() && !is_uri && !is_command;
        let cmd_matches = if is_command {
            matching_slash_commands(trimmed_search)
        } else {
            Vec::new()
        };
        let can_run_cmd = is_command && resolve_slash_command(trimmed_search).is_some();
        let search_matches = if is_text_search && !self.search_results_dismissed && self.active_menu.is_none() {
            self.collect_search_matches(trimmed_search)
        } else {
            Vec::new()
        };
        let linked_enabled = self.config.search_linked_objects;
        let linked_depth = self.config.search_linked_depth.clamp(1, 10);
        let linked_scanning = self.linked_search_in_flight;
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
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            // Left pill Logo badge
            .child(
                div()
                    .h(px(48.0))
                    .px_3p5()
                    .bg(theme.pill_bg)
                    .border_1()
                    .border_color(theme.card_border)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .flex_shrink_0()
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
                            .text_xs()
                            .child("1R"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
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
            // Centered pill Searchbar + Slash Command palette
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(640.0))
                    .h(px(44.0))
                    .px_3()
                    .rounded_full()
                    .bg(theme.input_bg)
                    .border_1()
                    .border_color(if self.add_node_mode || search_focused || is_command {
                        theme.accent
                    } else {
                        theme.input_border
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .child(self.search_input.clone()),
                    )
                    // Subtle keyboard shortcut hint when search bar is empty & unfocused
                    .when(search_text.is_empty() && !search_focused, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(theme.pill_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text_muted)
                                .child("Ctrl+K"),
                        )
                    })
                    // 1-click toggle for deep linked-object search when performing full-text search
                    .when(is_text_search, |el| {
                        el.child(
                            div()
                                .id("search-linked-toggle")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .bg(if linked_enabled {
                                    theme.accent_soft
                                } else {
                                    theme.pill_bg
                                })
                                .border_1()
                                .border_color(if linked_enabled {
                                    theme.accent_border
                                } else {
                                    theme.card_border
                                })
                                .hover(|s| s.bg(theme.accent_soft))
                                .text_color(if linked_enabled {
                                    theme.accent_text
                                } else {
                                    theme.text_secondary
                                })
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .whitespace_nowrap()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_search_linked_objects(cx);
                                }))
                                .child(if linked_enabled {
                                    if linked_scanning {
                                        format!("Linked ({linked_depth})…")
                                    } else {
                                        format!("Linked ({linked_depth})")
                                    }
                                } else {
                                    format!("+ Linked ({linked_depth})")
                                }),
                        )
                    })
                    .when(!search_text.is_empty(), |el| {
                        el.child(
                            div()
                                .id("search-clear-btn")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .size(px(24.0))
                                .rounded_full()
                                .hover(|s| s.bg(theme.pill_bg))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.search_input
                                        .update(cx, |inp, cx| inp.set_value("", cx));
                                    this.add_node_mode = false;
                                    this.search_results_dismissed = false;
                                    cx.notify();
                                }))
                                .child(icon_px(Icon::Close, 13.0, theme.text_muted)),
                        )
                    })
                    .when(is_command, |el| {
                        let raw_cmd = search_text.trim().to_string();
                        el.child(
                            div()
                                .id("search-run-cmd-btn")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .px_3p5()
                                .py_1()
                                .rounded_full()
                                .bg(if can_run_cmd {
                                    theme.accent
                                } else {
                                    theme.pill_bg
                                })
                                .hover(move |s| {
                                    if can_run_cmd {
                                        s.bg(theme.accent_hover)
                                    } else {
                                        s.bg(theme.card_border)
                                    }
                                })
                                .text_color(if can_run_cmd {
                                    rgb(0xffffff)
                                } else {
                                    theme.text_muted
                                })
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.execute_slash_command(&raw_cmd, true, window, cx);
                                }))
                                .child("Run"),
                        )
                    })
                    .when(is_uri, |el| {
                        let uri = search_text.trim().to_string();
                        el.child(
                            div()
                                .id("search-add-btn")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .px_3p5()
                                .py_1()
                                .rounded_full()
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .text_color(rgb(0xffffff))
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let pos = CanvasPoint {
                                        x: (200.0 - this.viewport.x) / this.viewport.zoom
                                            + (this.nodes.len() as f32) * 32.0,
                                        y: (140.0 - this.viewport.y) / this.viewport.zoom
                                            + (this.nodes.len() as f32) * 24.0,
                                    };
                                    this.record_undo_snapshot("Add card");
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
                                .flex_shrink_0()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .bg(if self.add_node_mode {
                                    theme.accent_soft
                                } else {
                                    theme.pill_bg
                                })
                                .border_1()
                                .border_color(if self.add_node_mode {
                                    theme.accent_border
                                } else {
                                    theme.card_border
                                })
                                .text_color(if self.add_node_mode {
                                    theme.accent_text
                                } else {
                                    theme.text_secondary
                                })
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.add_node_mode = !this.add_node_mode;
                                    cx.notify();
                                }))
                                .child(if self.add_node_mode {
                                    "Click canvas..."
                                } else {
                                    "Place"
                                }),
                        )
                    })
                    // Floating Slash Command autocomplete dropdown
                    .when(is_command && !cmd_matches.is_empty(), |el| {
                        el.child(
                            div()
                                .id("slash-command-palette")
                                .occlude()
                                .absolute()
                                .top(px(52.0))
                                .left_0()
                                .right_0()
                                .p_1p5()
                                .rounded_xl()
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .shadow_lg()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_scroll(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_pinch(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .text_color(theme.text_muted)
                                        .child("Slash Commands")
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(icon_px(
                                                    Icon::ArrowUpDown,
                                                    11.0,
                                                    theme.text_muted,
                                                ))
                                                .child("Navigate · Tab · Enter")
                                                .child(icon_px(
                                                    Icon::CornerDownLeft,
                                                    11.0,
                                                    theme.text_muted,
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("slash-command-palette-scroll")
                                        .max_h(px(300.0))
                                        .overflow_y_scroll()
                                        .track_scroll(&self.slash_cmd_scroll_handle)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .on_scroll(|_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .children({
                                            let active_cmd_idx = self
                                                .search_selected_idx
                                                .min(cmd_matches.len().saturating_sub(1));
                                            cmd_matches
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, def)| {
                                                    let cmd_name = def.name;
                                                    let is_active = idx == active_cmd_idx;
                                                    div()
                                                        .id(gpui::ElementId::Name(
                                                            format!("slash-cmd-{cmd_name}").into(),
                                                        ))
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_2()
                                                        .rounded_lg()
                                                        .bg(if is_active {
                                                            theme.accent_soft
                                                        } else {
                                                            gpui::rgba(0x00000000)
                                                        })
                                                        .border_1()
                                                        .border_color(if is_active {
                                                            theme.accent_border
                                                        } else {
                                                            gpui::rgba(0x00000000)
                                                        })
                                                        .hover(|s| s.bg(theme.accent_soft))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_3()
                                                        .on_hover(cx.listener(
                                                            move |this, &hovered, _, cx| {
                                                                if hovered
                                                                    && this.search_selected_idx
                                                                        != idx
                                                                {
                                                                    this.search_selected_idx = idx;
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.execute_slash_command(
                                                                    cmd_name, true, window, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(
                                                                    gpui::FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(theme.accent_text)
                                                                .child(cmd_name),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap_2()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(if is_active {
                                                                            theme.text_primary
                                                                        } else {
                                                                            theme.text_muted
                                                                        })
                                                                        .child(def.description),
                                                                )
                                                                .when(is_active, |el| {
                                                                    el.child(
                                                                        div()
                                                                            .px_1p5()
                                                                            .py_0p5()
                                                                            .rounded_sm()
                                                                            .bg(theme.card_bg)
                                                                            .border_1()
                                                                            .border_color(
                                                                                theme.accent_border,
                                                                            )
                                                                            .flex()
                                                                            .items_center()
                                                                            .justify_center()
                                                                            .child(icon_px(
                                                                                Icon::CornerDownLeft,
                                                                                12.0,
                                                                                theme.accent_text,
                                                                            )),
                                                                    )
                                                                }),
                                                        )
                                                })
                                                .collect::<Vec<_>>()
                                        }),
                                ),
                        )
                    })
                    // Floating Full-Text Search Results dropdown (loaded objects + optional linked objects)
                    .when(
                        is_text_search
                            && !self.search_results_dismissed
                            && self.active_menu.is_none(),
                        |el| {
                            let total_hits = search_matches.len();
                            let loaded_hits =
                                search_matches.iter().filter(|m| m.depth == 0).count();
                            let linked_hits = total_hits.saturating_sub(loaded_hits);
                            let summary = if linked_enabled {
                                if linked_scanning {
                                    format!(
                                        "{loaded_hits} loaded · {linked_hits} linked · scanning up to {linked_depth} deep…"
                                    )
                                } else {
                                    format!(
                                        "{total_hits} match(es) ({loaded_hits} loaded · {linked_hits} linked, depth {linked_depth})"
                                    )
                                }
                            } else {
                                format!("{loaded_hits} match(es) in loaded objects")
                            };

                            el.child(
                                div()
                                    .id("full-text-search-results")
                                    .occlude()
                                    .absolute()
                                    .top(px(52.0))
                                    .left_0()
                                    .right_0()
                                    .rounded_xl()
                                    .bg(theme.card_bg)
                                    .border_1()
                                    .border_color(theme.card_border)
                                    .shadow_lg()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_scroll(|_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_pinch(|_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    // Results header bar
                                    .child(
                                        div()
                                            .px_3()
                                            .py_2()
                                            .bg(theme.card_header_bg)
                                            .border_b_1()
                                            .border_color(theme.card_border)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_muted)
                                                    .child(summary),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .when(!search_matches.is_empty(), |h| {
                                                        h.child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap_1()
                                                                .text_xs()
                                                                .text_color(theme.text_muted)
                                                                .child(icon_px(
                                                                    Icon::ArrowUpDown,
                                                                    11.0,
                                                                    theme.text_muted,
                                                                ))
                                                                .child("Navigate · Enter")
                                                                .child(icon_px(
                                                                    Icon::CornerDownLeft,
                                                                    11.0,
                                                                    theme.text_muted,
                                                                )),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id("search-results-hide-btn")
                                                            .cursor_pointer()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .hover(|s| s.bg(theme.pill_bg))
                                                            .text_xs()
                                                            .text_color(theme.text_muted)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.search_results_dismissed = true;
                                                                cx.notify();
                                                            }))
                                                            .child("Hide"),
                                                    ),
                                            ),
                                    )
                                    // Scrollable results body
                                    .child(
                                        div()
                                            .id("full-text-search-results-scroll")
                                            .max_h(px(320.0))
                                            .overflow_y_scroll()
                                            .track_scroll(&self.search_results_scroll_handle)
                                            .p_1p5()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .on_scroll(|_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .when(search_matches.is_empty(), |list| {
                                                list.child(
                                                    div()
                                                        .px_3()
                                                        .py_4()
                                                        .flex()
                                                        .flex_col()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(
                                                                    gpui::FontWeight::MEDIUM,
                                                                )
                                                                .text_color(theme.text_secondary)
                                                                .child(if linked_scanning {
                                                                    "Scanning linked objects…"
                                                                } else {
                                                                    "No matching objects found"
                                                                }),
                                                        )
                                                        .when(
                                                            !linked_enabled
                                                                && !self.nodes.is_empty(),
                                                            |empty| {
                                                                empty.child(
                                                                    div()
                                                                        .id("search-enable-linked-cta")
                                                                        .cursor_pointer()
                                                                        .px_2p5()
                                                                        .py_1()
                                                                        .rounded_md()
                                                                        .bg(theme.accent_soft)
                                                                        .border_1()
                                                                        .border_color(
                                                                            theme.accent_border,
                                                                        )
                                                                        .text_xs()
                                                                        .font_weight(
                                                                            gpui::FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(
                                                                            theme.accent_text,
                                                                        )
                                                                        .on_click(cx.listener(
                                                                            |this, _, _, cx| {
                                                                                this.toggle_search_linked_objects(cx);
                                                                            },
                                                                        ))
                                                                        .child(format!(
                                                                            "Also search linked objects ({linked_depth} levels deep)"
                                                                        )),
                                                                )
                                                            },
                                                        ),
                                                )
                                            })
                                            .children({
                                                let visible_count = search_matches.len().min(25);
                                                let active_sr_idx = self
                                                    .search_selected_idx
                                                    .min(visible_count.saturating_sub(1));
                                                search_matches.into_iter().take(25).enumerate().map(
                                                    |(idx, m)| {
                                                        let target_uri = m.uri.clone();
                                                        let matched_row_id =
                                                            m.matched_row_id.clone();
                                                        let search_query =
                                                            trimmed_search.to_string();
                                                        let is_linked = m.depth > 0;
                                                        let is_active = idx == active_sr_idx;
                                                        div()
                                                            .id(gpui::ElementId::Name(
                                                                format!("sr-{}", m.uri).into(),
                                                            ))
                                                            .cursor_pointer()
                                                            .px_3()
                                                            .py_2()
                                                            .rounded_lg()
                                                            .bg(if is_active {
                                                                theme.accent_soft
                                                            } else {
                                                                gpui::rgba(0x00000000)
                                                            })
                                                            .border_1()
                                                            .border_color(if is_active {
                                                                theme.accent_border
                                                            } else {
                                                                gpui::rgba(0x00000000)
                                                            })
                                                            .hover(|s| s.bg(theme.accent_soft))
                                                            .flex()
                                                            .flex_col()
                                                            .gap_0p5()
                                                            .on_hover(cx.listener(
                                                                move |this, &hovered, _, cx| {
                                                                    if hovered
                                                                        && this.search_selected_idx
                                                                            != idx
                                                                    {
                                                                        this.search_selected_idx =
                                                                            idx;
                                                                        cx.notify();
                                                                    }
                                                                },
                                                            ))
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.focus_or_spawn_search_result(
                                                                        target_uri.clone(),
                                                                        matched_row_id.clone(),
                                                                        search_query.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .gap_2()
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .items_center()
                                                                            .gap_1p5()
                                                                            .min_w_0()
                                                                            .child(
                                                                                div()
                                                                                    .px_1p5()
                                                                                    .py_0p5()
                                                                                    .rounded_md()
                                                                                    .bg(theme.pill_bg)
                                                                                    .border_1()
                                                                                    .border_color(
                                                                                        theme.card_border,
                                                                                    )
                                                                                    .text_xs()
                                                                                    .font_weight(
                                                                                        gpui::FontWeight::SEMIBOLD,
                                                                                    )
                                                                                    .text_color(
                                                                                        theme.text_primary,
                                                                                    )
                                                                                    .child(
                                                                                        m.type_short,
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .font_weight(
                                                                                        gpui::FontWeight::MEDIUM,
                                                                                    )
                                                                                    .text_color(
                                                                                        if is_active {
                                                                                            theme.text_primary
                                                                                        } else {
                                                                                            theme.text_secondary
                                                                                        },
                                                                                    )
                                                                                    .truncate()
                                                                                    .child(
                                                                                        m.short_id,
                                                                                    ),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .items_center()
                                                                            .gap_1p5()
                                                                            .flex_shrink_0()
                                                                            .child(
                                                                                div()
                                                                                    .px_1p5()
                                                                                    .py_0p5()
                                                                                    .rounded_md()
                                                                                    .bg(if is_linked {
                                                                                        theme.accent_soft
                                                                                    } else {
                                                                                        theme.success_soft
                                                                                    })
                                                                                    .text_xs()
                                                                                    .font_weight(
                                                                                        gpui::FontWeight::MEDIUM,
                                                                                    )
                                                                                    .text_color(if is_linked {
                                                                                        theme.accent_text
                                                                                    } else {
                                                                                        theme.success_text
                                                                                    })
                                                                                    .child(if is_linked {
                                                                                        format!(
                                                                                            "Linked · L{}",
                                                                                            m.depth
                                                                                        )
                                                                                    } else {
                                                                                        "Loaded"
                                                                                            .to_string()
                                                                                    }),
                                                                            )
                                                                            .when(
                                                                                is_active,
                                                                                |el| {
                                                                                    el.child(
                                                                                        div()
                                                                                            .px_1p5()
                                                                                            .py_0p5()
                                                                                            .rounded_sm()
                                                                                            .bg(theme.card_bg)
                                                                                            .border_1()
                                                                                            .border_color(theme.accent_border)
                                                                                            .flex()
                                                                                            .items_center()
                                                                                            .justify_center()
                                                                                            .child(icon_px(
                                                                                                Icon::CornerDownLeft,
                                                                                                12.0,
                                                                                                theme.accent_text,
                                                                                            )),
                                                                                    )
                                                                                },
                                                                            ),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(if is_active {
                                                                        theme.text_secondary
                                                                    } else {
                                                                        theme.text_muted
                                                                    })
                                                                    .truncate()
                                                                    .child(m.snippet),
                                                            )
                                                    },
                                                )
                                                .collect::<Vec<_>>()
                                            }),
                                    ),
                            )
                        },
                    ),
            )
            // Right pill Action Tray
            .child(
                div()
                    .h(px(48.0))
                    .px_2p5()
                    .bg(theme.pill_bg)
                    .border_1()
                    .border_color(theme.card_border)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    // Bulk Events shortcut when >1 card selected
                    .when(selected_count > 1, |el| {
                        el.child(
                            div()
                                .id("btn-bulk-events")
                                .cursor_pointer()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .bg(theme.accent_soft)
                                .border_1()
                                .border_color(theme.accent_border)
                                .hover(|s| s.bg(theme.accent).text_color(rgb(0xffffff)))
                                .text_color(theme.accent_text)
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_menu(MenuTab::Events, cx);
                                }))
                                .child(format!("Bulk Event ({selected_count})")),
                        )
                    })
                    // Fixed-width Live Watch Toggle with synchronized 240ms ease-in-out
                    // thumb slide + track fill + pill surface + border + label color morph.
                    .child({
                        let watch_seq = self.watch_anim_seq;
                        let from_bg = if live_watch {
                            theme.card_bg
                        } else {
                            theme.success_soft
                        };
                        let to_bg = if live_watch {
                            theme.success_soft
                        } else {
                            theme.card_bg
                        };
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
                        let from_track = if live_watch {
                            theme.input_border
                        } else {
                            theme.success
                        };
                        let to_track = if live_watch {
                            theme.success
                        } else {
                            theme.input_border
                        };
                        let from_text = if live_watch {
                            theme.text_muted
                        } else {
                            theme.success_text
                        };
                        let to_text = if live_watch {
                            theme.success_text
                        } else {
                            theme.text_muted
                        };
                        let from_thumb_x = if live_watch { 2.0_f32 } else { 14.0_f32 };
                        let to_thumb_x = if live_watch { 14.0_f32 } else { 2.0_f32 };

                        div()
                            .id("btn-live-watch")
                            .cursor_pointer()
                            .w(px(86.0))
                            .h(px(32.0))
                            .px_2p5()
                            .rounded_full()
                            .border_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_live_watch(cx);
                            }))
                            .child(
                                // Mini toggle track + sliding thumb
                                div()
                                    .relative()
                                    .w(px(26.0))
                                    .h(px(14.0))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(2.0))
                                            .size(px(10.0))
                                            .rounded_full()
                                            .bg(rgb(0xffffff))
                                            .shadow_xs()
                                            .with_animation(
                                                gpui::ElementId::Name(
                                                    format!("watch-thumb-{watch_seq}").into(),
                                                ),
                                                transition_smooth_240ms(),
                                                move |thumb, t| {
                                                    let p = if watch_seq == 0 { 1.0 } else { t };
                                                    let x = from_thumb_x
                                                        + (to_thumb_x - from_thumb_x) * p;
                                                    thumb.left(px(x))
                                                },
                                            ),
                                    )
                                    .with_animation(
                                        gpui::ElementId::Name(
                                            format!("watch-track-{watch_seq}").into(),
                                        ),
                                        transition_smooth_240ms(),
                                        move |track, t| {
                                            let p = if watch_seq == 0 { 1.0 } else { t };
                                            track.bg(lerp_rgba(from_track, to_track, p))
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Live"),
                            )
                            .with_animation(
                                gpui::ElementId::Name(format!("watch-pill-{watch_seq}").into()),
                                transition_smooth_240ms(),
                                move |el, t| {
                                    let p = if watch_seq == 0 { 1.0 } else { t };
                                    el.bg(lerp_rgba(from_bg, to_bg, p))
                                        .border_color(lerp_rgba(from_border, to_border, p))
                                        .text_color(lerp_rgba(from_text, to_text, p))
                                },
                            )
                    })
                    // Primary action: Create Logistics Object (+)
                    .child(self.header_icon_button(
                        "btn-add-lo",
                        Icon::Plus,
                        true,
                        self.active_menu == Some(MenuTab::Create),
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::Create, cx);
                        }),
                    ))
                    // History & Live Changes (Clock + subtle notification dot when entries exist)
                    .child(self.header_icon_button(
                        "btn-history",
                        Icon::History,
                        false,
                        self.active_menu == Some(MenuTab::History),
                        history_count > 0,
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::History, cx);
                        }),
                    ))
                    // Side Notification Center (Bell + unread dot when notifications exist)
                    .child(self.header_icon_button(
                        "btn-notifications",
                        Icon::Bell,
                        false,
                        self.notification_center_open,
                        self.unread_notifications > 0,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_notification_center(cx);
                        }),
                    ))
                    // Unified Menu / Settings (Gear)
                    .child(self.header_icon_button(
                        "btn-server-mgr",
                        Icon::Settings,
                        false,
                        self.active_menu.is_some()
                            && self.active_menu != Some(MenuTab::Create)
                            && self.active_menu != Some(MenuTab::History),
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.open_menu(MenuTab::Servers, cx);
                        }),
                    ))
                    // Dark / Light Mode Switch
                    .child(self.header_icon_button(
                        "btn-theme",
                        if self.is_dark_mode() {
                            Icon::Sun
                        } else {
                            Icon::Moon
                        },
                        false,
                        false,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_theme(cx);
                        }),
                    )),
            )
    }

    fn header_icon_button(
        &self,
        id: &'static str,
        icon: Icon,
        primary: bool,
        active: bool,
        has_dot: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let theme = self.theme();
        let (bg, hover_bg, border, text) = if primary {
            (
                if active {
                    theme.accent_hover
                } else {
                    theme.accent
                },
                theme.accent_hover,
                theme.accent,
                rgb(0xffffff),
            )
        } else if active {
            (
                theme.accent_soft,
                theme.accent_soft,
                theme.accent_border,
                theme.accent_text,
            )
        } else {
            (
                theme.card_bg,
                theme.card_border,
                theme.card_border,
                theme.text_primary,
            )
        };

        div()
            .id(id)
            .relative()
            .cursor_pointer()
            .size(px(34.0))
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(border)
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .justify_center()
            .on_click(on_click)
            .child(icon_px(icon, 16.0, text))
            .when(has_dot, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .right(px(2.0))
                        .size(px(7.0))
                        .rounded_full()
                        .bg(theme.accent)
                        .border_1()
                        .border_color(theme.card_bg),
                )
            })
    }
}
