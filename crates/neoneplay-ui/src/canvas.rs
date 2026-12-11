use gpui::{
    AnimationExt, ClipboardItem, Context, InteractiveElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, ScrollEvent, Styled, Window, canvas,
    div, point, prelude::*, px, rgb, rgba,
};
use neoneplay_core::{
    CanvasPoint, FieldDiffKind, StagedChange, StagedOp, jsonld::is_valid_http_url,
};

use crate::NeonePlayApp;
use crate::state::{
    CARD_WIDTH, ExpansionState, HistoryViewMode, LoNodeState, MenuTab,
    compute_floating_edge_anchors, is_rect_in_viewport,
};
use crate::theme::{parse_hex_color, transition_200ms};

impl NeonePlayApp {
    /// Full-viewport infinite dotted canvas with GPU-rendered floating bezier edges,
    /// `LOCard` nodes, zoom controls, and MiniMap (1-to-1 with `Canvas.js` + `LOCard.js`).
    pub fn render_canvas(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let viewport = self.viewport;
        let vp_size = window.viewport_size();
        let vw: f32 = vp_size.width.into();
        let vh: f32 = vp_size.height.into();
        const CULL_MARGIN: f32 = 80.0;

        let modal_open = self.active_menu.is_some() || self.closing_menu.is_some();
        let search_filter = if modal_open {
            String::new()
        } else {
            self.search_input.read(cx).text().trim().to_lowercase()
        };
        let filter_active = !search_filter.is_empty() && !is_valid_http_url(&search_filter);

        // Precompute floating edge geometry — culled to only edges intersecting the viewport!
        let edge_draw_list: Vec<_> = self
            .edges
            .iter()
            .filter_map(|edge| {
                let src = self.nodes.get(&edge.source)?;
                let dst = self.nodes.get(&edge.target)?;
                let anchors = compute_floating_edge_anchors(
                    src.position,
                    CARD_WIDTH,
                    src.expansion.card_height(),
                    dst.position,
                    CARD_WIDTH,
                    dst.expansion.card_height(),
                );
                let sx = anchors.sx * viewport.zoom + viewport.x;
                let sy = anchors.sy * viewport.zoom + viewport.y;
                let tx = anchors.tx * viewport.zoom + viewport.x;
                let ty = anchors.ty * viewport.zoom + viewport.y;
                let min_x = sx.min(tx);
                let min_y = sy.min(ty);
                let w = (sx - tx).abs();
                let h = (sy - ty).abs();
                if !is_rect_in_viewport(min_x, min_y, w, h, vw, vh, CULL_MARGIN) {
                    return None;
                }
                Some((anchors, edge.label.clone().unwrap_or_default()))
            })
            .collect();

        let edge_stroke = theme.edge_stroke;
        let dot_color = theme.dot_color;

        // Viewport-culled visible edge label pills
        let visible_edge_labels: Vec<_> = edge_draw_list
            .iter()
            .filter_map(|(anchors, label)| {
                if label.is_empty() {
                    return None;
                }
                let mx = ((anchors.sx + anchors.tx) * 0.5) * viewport.zoom + viewport.x;
                let my = ((anchors.sy + anchors.ty) * 0.5) * viewport.zoom + viewport.y - 12.0;
                if !is_rect_in_viewport(mx - 40.0, my, 80.0, 24.0, vw, vh, CULL_MARGIN) {
                    return None;
                }
                Some(
                    div()
                        .absolute()
                        .left(px(mx - 40.0))
                        .top(px(my))
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(theme.edge_label_bg)
                        .text_xs()
                        .text_color(rgb(0xffffff))
                        .child(label.clone()),
                )
            })
            .collect();

        // Viewport-culled LOCard nodes (only build & render cards inside the visible viewport!)
        let mut node_uris: Vec<String> = self.nodes.keys().cloned().collect();
        node_uris.sort();
        let is_empty_canvas = node_uris.is_empty();
        let dragging_uri = self.dragging_node.as_ref().map(|(u, _, _)| u.as_str());
        let card_elements: Vec<_> = node_uris
            .iter()
            .filter_map(|uri| {
                let node = self.nodes.get(uri)?;
                let sx = node.position.x * viewport.zoom + viewport.x;
                let sy = node.position.y * viewport.zoom + viewport.y;
                let is_dragging = dragging_uri == Some(uri.as_str());
                if !is_dragging
                    && !is_rect_in_viewport(
                        sx,
                        sy,
                        CARD_WIDTH + 24.0,
                        node.expansion.card_height(),
                        vw,
                        vh,
                        CULL_MARGIN,
                    )
                {
                    return None;
                }
                let highlighted = filter_active
                    && (node.uri.to_lowercase().contains(&search_filter)
                        || node.type_short_name().to_lowercase().contains(&search_filter)
                        || node
                            .rows
                            .iter()
                            .any(|r| r.value.to_lowercase().contains(&search_filter)));
                Some(self.render_lo_card(node, highlighted, cx).into_any_element())
            })
            .collect();

        div()
            .id("neoneplay-canvas")
            .relative()
            .size_full()
            .bg(theme.canvas_bg)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let mx: f32 = event.position.x.into();
                    let my: f32 = event.position.y.into();
                    if this.add_node_mode {
                        let uri = this.search_input.read(cx).text().trim().to_string();
                        this.add_node_mode = false;
                        if is_valid_http_url(&uri) {
                            let world = CanvasPoint {
                                x: (mx - this.viewport.x) / this.viewport.zoom,
                                y: (my - this.viewport.y) / this.viewport.zoom,
                            };
                            this.add_and_fetch_lo(uri, world, cx);
                            this.search_input.update(cx, |inp, cx| inp.set_value("", cx));
                        }
                    } else {
                        this.panning_canvas = Some((mx - this.viewport.x, my - this.viewport.y));
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let mx: f32 = event.position.x.into();
                let my: f32 = event.position.y.into();
                if let Some((ref uri, offset_x, offset_y)) = this.dragging_node.clone() {
                    if let Some(node) = this.nodes.get_mut(uri) {
                        node.position.x = (mx - this.viewport.x) / this.viewport.zoom - offset_x;
                        node.position.y = (my - this.viewport.y) / this.viewport.zoom - offset_y;
                        cx.notify();
                    }
                } else if let Some((start_x, start_y)) = this.panning_canvas {
                    this.viewport.x = mx - start_x;
                    this.viewport.y = my - start_y;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _, cx| {
                    if this.dragging_node.is_some() || this.panning_canvas.is_some() {
                        this.dragging_node = None;
                        this.panning_canvas = None;
                        this.persist_config();
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = match event.delta {
                    gpui::ScrollDelta::Lines(p) => p.y * 0.08,
                    gpui::ScrollDelta::Pixels(p) => {
                        let py: f32 = p.y.into();
                        py * 0.002
                    }
                };
                this.viewport.zoom = (this.viewport.zoom + delta).clamp(0.25, 2.5);
                cx.notify();
            }))
            // Layer 1: GPU-painted dotted grid + floating bezier edges + arrowheads
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        // Draw dotted background grid (optimized 32px spacing + skip when occluded by modal for 120fps animations!)
                        let bw: f32 = bounds.size.width.into();
                        let bh: f32 = bounds.size.height.into();
                        let bx: f32 = bounds.origin.x.into();
                        let by: f32 = bounds.origin.y.into();

                        if !modal_open {
                            // Double step smoothly when zoomed out so dot quad count stays bounded at every zoom level
                            let mut step = 32.0 * viewport.zoom;
                            while step < 28.0 {
                                step *= 2.0;
                            }
                            let ox = viewport.x.rem_euclid(step);
                            let oy = viewport.y.rem_euclid(step);

                            let mut y = oy;
                            while y < bh {
                                let mut x = ox;
                                while x < bw {
                                    let dot_bounds = gpui::Bounds {
                                        origin: point(px(bx + x), px(by + y)),
                                        size: gpui::size(px(2.0), px(2.0)),
                                    };
                                    window.paint_quad(gpui::fill(dot_bounds, dot_color));
                                    x += step;
                                }
                                y += step;
                            }
                        }

                        // Draw floating cubic bezier edges + arrowheads
                        for (anchors, _label) in &edge_draw_list {
                            let sx = bx + anchors.sx * viewport.zoom + viewport.x;
                            let sy = by + anchors.sy * viewport.zoom + viewport.y;
                            let tx = bx + anchors.tx * viewport.zoom + viewport.x;
                            let ty = by + anchors.ty * viewport.zoom + viewport.y;
                            let dx = (tx - sx) * 0.45;

                            let mut builder = PathBuilder::stroke(px(2.5 * viewport.zoom.max(0.6)));
                            builder.move_to(point(px(sx), px(sy)));
                            builder.cubic_bezier_to(
                                point(px(tx), px(ty)),
                                point(px(sx + dx), px(sy)),
                                point(px(tx - dx), px(ty)),
                            );
                            if let Ok(path) = builder.build() {
                                window.paint_path(path, edge_stroke);
                            }

                            // Arrowhead at target
                            let angle = (ty - sy).atan2(tx - sx);
                            let head_len = 10.0 * viewport.zoom.max(0.6);
                            let a1 = angle + 2.65;
                            let a2 = angle - 2.65;
                            let mut arrow = PathBuilder::stroke(px(2.5 * viewport.zoom.max(0.6)));
                            arrow.move_to(point(px(tx + head_len * a1.cos()), px(ty + head_len * a1.sin())));
                            arrow.line_to(point(px(tx), px(ty)));
                            arrow.line_to(point(px(tx + head_len * a2.cos()), px(ty + head_len * a2.sin())));
                            if let Ok(path) = arrow.build() {
                                window.paint_path(path, edge_stroke);
                            }
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            // Layer 2: Viewport-culled floating edge label pills
            .children(visible_edge_labels)
            // Layer 3: Empty-state welcome hint when no cards are on canvas
            .when(is_empty_canvas, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .p_6()
                                .rounded_3xl()
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .shadow_lg()
                                .max_w(px(460.0))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .child("Welcome to NE:ONE Play (ONE Record 2026-07)"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.text_secondary)
                                        .child("Paste any ONE Record Logistics Object URI into the search bar above and click Add, or click ⚙ to configure your NE:ONE servers (with persistent connections, auto-renewing tokens, and OIDC/SAML SSO)."),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("empty-open-servers")
                                                .cursor_pointer()
                                                .px_4()
                                                .py_2()
                                                .rounded_full()
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .text_color(rgb(0xffffff))
                                                .text_sm()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.active_menu = Some(MenuTab::Servers);
                                                    cx.notify();
                                                }))
                                                .child("Configure Servers"),
                                        )
                                        .child(
                                            div()
                                                .id("empty-create-lo")
                                                .cursor_pointer()
                                                .px_4()
                                                .py_2()
                                                .rounded_full()
                                                .bg(theme.pill_bg)
                                                .border_1()
                                                .border_color(theme.card_border)
                                                .text_sm()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.active_menu = Some(MenuTab::Create);
                                                    cx.notify();
                                                }))
                                                .child("Create Logistics Object"),
                                        ),
                                ),
                        ),
                )
            })
            // Layer 4: LOCard nodes
            .children(card_elements)
            // Layer 5: Bottom-left Zoom Controls (1-to-1 with ReactFlow <Controls />)
            .child(
                div()
                    .absolute()
                    .bottom_4()
                    .left_4()
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.card_border)
                    .rounded_xl()
                    .shadow_md()
                    .p_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("zoom-in")
                            .cursor_pointer()
                            .size(px(28.0))
                            .rounded_lg()
                            .hover(|s| s.bg(theme.pill_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viewport.zoom = (this.viewport.zoom * 1.2).min(2.5);
                                cx.notify();
                            }))
                            .child("+"),
                    )
                    .child(
                        div()
                            .id("zoom-out")
                            .cursor_pointer()
                            .size(px(28.0))
                            .rounded_lg()
                            .hover(|s| s.bg(theme.pill_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viewport.zoom = (this.viewport.zoom / 1.2).max(0.25);
                                cx.notify();
                            }))
                            .child("−"),
                    )
                    .child(
                        div()
                            .id("zoom-reset")
                            .cursor_pointer()
                            .size(px(28.0))
                            .rounded_lg()
                            .hover(|s| s.bg(theme.pill_bg))
                            .text_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viewport = Default::default();
                                cx.notify();
                            }))
                            .child("1:1"),
                    ),
            )
            // Layer 6: Bottom-right MiniMap (1-to-1 with ReactFlow <MiniMap />)
            .when(!self.nodes.is_empty(), |el| {
                let mini_nodes: Vec<_> = self
                    .nodes
                    .values()
                    .map(|n| {
                        let color = self
                            .find_server_for_uri(&n.uri)
                            .map(|s| parse_hex_color(&s.color))
                            .unwrap_or(theme.accent);
                        (n.position, color)
                    })
                    .collect();
                el.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .right_4()
                        .w(px(160.0))
                        .h(px(100.0))
                        .rounded_xl()
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.card_border)
                        .shadow_md()
                        .overflow_hidden()
                        .children(mini_nodes.into_iter().map(|(pos, color)| {
                            let mx = (pos.x * 0.05 + 40.0).clamp(4.0, 144.0);
                            let my = (pos.y * 0.05 + 25.0).clamp(4.0, 88.0);
                            div()
                                .absolute()
                                .left(px(mx))
                                .top(px(my))
                                .w(px(14.0))
                                .h(px(8.0))
                                .rounded_sm()
                                .bg(color)
                        })),
                )
            })
    }

    /// 1-to-1 `LOCard` component matching `src/components/Canvas/LOCard.js` + `PropList.js`.
    fn render_lo_card(
        &self,
        node: &LoNodeState,
        highlighted: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let server = self.find_server_for_uri(&node.uri);
        let stripe_color = server
            .map(|s| parse_hex_color(&s.color))
            .unwrap_or(theme.accent);
        let org_name = server
            .map(|s| s.org_name.clone())
            .unwrap_or_else(|| {
                url::Url::parse(&node.uri)
                    .ok()
                    .and_then(|u| u.host_str().map(ToString::to_string))
                    .unwrap_or_else(|| "Unknown Server".into())
            });

        let sx = node.position.x * self.viewport.zoom + self.viewport.x;
        let sy = node.position.y * self.viewport.zoom + self.viewport.y;
        let is_selected = self.hub.selected_nodes.contains(&node.uri);

        let uri_drag = node.uri.clone();
        let uri_copy = node.uri.clone();
        let uri_expand = node.uri.clone();
        let uri_links = node.uri.clone();
        let uri_reload = node.uri.clone();
        let uri_events = node.uri.clone();
        let uri_edit = node.uri.clone();
        let uri_revert = node.uri.clone();
        let uri_delete = node.uri.clone();
        let uri_audit = node.uri.clone();
        let uri_history = node.uri.clone();
        let uri_select = node.uri.clone();
        let diff_count = node.last_diffs.len();

        let type_name = node.type_short_name();
        let rev_label = node
            .response
            .as_ref()
            .and_then(|r| r.latest_revision)
            .map(|r| format!("rv. {r}"));
        let last_mod = node
            .response
            .as_ref()
            .and_then(|r| r.last_modified.clone());
        let link_count = node.links.len();
        let is_older = node.is_older_revision();
        let expansion = node.expansion;
        let in_edit = node.in_edit;

        div()
            .id(gpui::ElementId::Name(format!("card-{}", node.uri).into()))
            .absolute()
            .left(px(sx))
            .top(px(sy))
            .w(px(CARD_WIDTH))
            .rounded_xl()
            .bg(theme.card_bg)
            .border_2()
            .border_color(if highlighted {
                theme.warning
            } else if is_selected {
                theme.accent_hover
            } else {
                theme.card_border
            })
            .shadow_lg()
            // Header row (drag handle)
            .child(
                div()
                    .id(gpui::ElementId::Name(format!("hdr-{}", node.uri).into()))
                    .relative()
                    .w_full()
                    .h(px(110.0))
                    .rounded_t_xl()
                    .bg(if node.error.is_some() {
                        theme.card_error_bg
                    } else {
                        theme.card_header_bg
                    })
                    .border_b_1()
                    .border_color(theme.card_border)
                    .flex()
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let mx: f32 = event.position.x.into();
                            let my: f32 = event.position.y.into();
                            if let Some(n) = this.nodes.get(&uri_drag) {
                                let world_x = (mx - this.viewport.x) / this.viewport.zoom;
                                let world_y = (my - this.viewport.y) / this.viewport.zoom;
                                this.dragging_node = Some((
                                    uri_drag.clone(),
                                    world_x - n.position.x,
                                    world_y - n.position.y,
                                ));
                            }
                            this.hub.selected_lo_uri = Some(uri_drag.clone());
                            cx.notify();
                        }),
                    )
                    // Colored left organization stripe (1-to-1 with LOCard.js)
                    .child(
                        div()
                            .w(px(12.0))
                            .h_full()
                            .rounded_tl_xl()
                            .bg(stripe_color),
                    )
                    // Main header content
                    .child(
                        div()
                            .flex_1()
                            .px_3()
                            .py_2()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .overflow_hidden()
                            // Top row: Icon + LO: Type + rv. badge + multi-select checkbox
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
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("sel-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .size(px(18.0))
                                                    .rounded_sm()
                                                    .border_1()
                                                    .border_color(theme.accent)
                                                    .bg(if is_selected {
                                                        theme.accent
                                                    } else {
                                                        rgba(0x00000000)
                                                    })
                                                    .text_xs()
                                                    .text_color(rgb(0xffffff))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if !this
                                                            .hub
                                                            .selected_nodes
                                                            .remove(&uri_select)
                                                        {
                                                            this.hub
                                                                .selected_nodes
                                                                .insert(uri_select.clone());
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(if is_selected { "✓" } else { "" }),
                                            )
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::NORMAL)
                                                    .child("LO:"),
                                            )
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(if node.loading {
                                                        "Loading...".to_string()
                                                    } else if node.error.is_some() {
                                                        "Error".to_string()
                                                    } else {
                                                        type_name
                                                    }),
                                            ),
                                    )
                                    .when(diff_count > 0, |el| {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(theme.warning)
                                                .text_color(rgb(0xffffff))
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .child(format!("Δ {diff_count}")),
                                        )
                                    })
                                    .when_some(rev_label, |el, rv| {
                                        el.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_lg()
                                                .bg(theme.pill_bg)
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .child(rv),
                                        )
                                    }),
                            )
                            // Middle row: Org Name + Copyable Short @id
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(org_name),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("copy-{}", node.uri).into(),
                                            ))
                                            .cursor_pointer()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(theme.pill_bg)
                                            .hover(|s| s.bg(theme.card_border))
                                            .text_xs()
                                            .text_color(theme.text_secondary)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    uri_copy.clone(),
                                                ));
                                                this.show_toast("Copied URI to clipboard", false, cx);
                                            }))
                                            .child(node.short_id()),
                                    ),
                            )
                            // Bottom row: Last-modified + Expand chevron
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(
                                                node.error
                                                    .clone()
                                                    .or(last_mod)
                                                    .unwrap_or_default(),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("exp-{}", node.uri).into(),
                                            ))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .hover(|s| s.bg(theme.pill_bg))
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(n) = this.nodes.get_mut(&uri_expand) {
                                                    n.prev_body_height = match n.expansion {
                                                        ExpansionState::Closed => 0.0,
                                                        ExpansionState::Folded => 240.0,
                                                        ExpansionState::Expanded => 420.0,
                                                    };
                                                    n.expansion = n.expansion.next();
                                                    n.expand_anim_seq =
                                                        n.expand_anim_seq.wrapping_add(1);
                                                }
                                                cx.notify();
                                            }))
                                            .child(match expansion {
                                                ExpansionState::Closed => "⌄",
                                                ExpansionState::Folded => "›",
                                                ExpansionState::Expanded => "⌃",
                                            }),
                                    ),
                            ),
                    )
                    // Right-edge floating action pills (Links count + Reload) — 1-to-1 with LOCard.js!
                    .when(link_count > 0 && !is_older, |el| {
                        el.child(
                            div()
                                .id(gpui::ElementId::Name(format!("links-{}", node.uri).into()))
                                .cursor_pointer()
                                .absolute()
                                .right(px(-18.0))
                                .top(px(12.0))
                                .px_2()
                                .py_1()
                                .rounded_full()
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .shadow_md()
                                .hover(|s| s.bg(theme.pill_bg))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.spawn_linked_objects(&uri_links, cx);
                                }))
                                .child(format!("{link_count} ⛓")),
                        )
                    })
                    .child(
                        div()
                            .id(gpui::ElementId::Name(format!("reload-{}", node.uri).into()))
                            .cursor_pointer()
                            .absolute()
                            .right(px(-14.0))
                            .top(px(52.0))
                            .size(px(26.0))
                            .rounded_full()
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.card_border)
                            .shadow_md()
                            .hover(|s| s.bg(theme.pill_bg))
                            .text_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.fetch_lo(uri_reload.clone(), None, cx);
                            }))
                            .child("↻"),
                    ),
            )
            // Expanded Property List & Card Action Footer (200ms smooth height + opacity transition + scrollable overflow)
            .when(expansion != ExpansionState::Closed, |el| {
                let target_h = if expansion == ExpansionState::Folded {
                    200.0
                } else {
                    380.0
                };
                let from_h = node.prev_body_height;
                let to_h = target_h + 64.0;
                let card_uri = node.uri.clone();
                let diff_map: std::collections::HashMap<&str, &neoneplay_core::FieldDiff> =
                    if node.last_diffs.is_empty() {
                        std::collections::HashMap::new()
                    } else {
                        node.last_diffs
                            .iter()
                            .map(|d| (d.row_id.as_str(), d))
                            .collect()
                    };
                let anim_id = gpui::ElementId::Name(
                    format!("card-exp-{}-{}", node.uri, node.expand_anim_seq).into(),
                );
                el.child(
                    div()
                        .w_full()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        // Scrollable property rows (borrows &node.rows with O(1) diff lookup — zero Vec clones per frame)
                        .child(
                            div()
                                .id(gpui::ElementId::Name(format!("props-{}", node.uri).into()))
                                .w_full()
                                .max_h(px(target_h))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(node.rows.iter().take(40).map(|row| {
                                    let indent_px = px((row.indentation as f32) * 12.0);
                                    let target_uri = row.value.clone();
                                    let edge_label = row.label.clone();
                                    let src_uri = card_uri.clone();
                                    let del_row = if in_edit && !row.is_embedded_obj {
                                        Some(row.clone())
                                    } else {
                                        None
                                    };
                                    let del_src = card_uri.clone();
                                    let row_diff = diff_map.get(row.id.as_str()).copied();
                                    let row_bg = match row_diff.map(|d| d.kind) {
                                        Some(FieldDiffKind::Added) => rgba(0x22c55e28),
                                        Some(FieldDiffKind::Modified) => rgba(0xf59e0b28),
                                        Some(FieldDiffKind::Removed) => rgba(0xef444428),
                                        None => rgba(0x00000000),
                                    };
                                    let diff_hint = row_diff.map(|d| match d.kind {
                                        FieldDiffKind::Added => "+ NEW".to_string(),
                                        FieldDiffKind::Modified => format!(
                                            "was: {}",
                                            d.old_value.as_deref().unwrap_or("")
                                        ),
                                        FieldDiffKind::Removed => "- DEL".to_string(),
                                    });

                                    div()
                                        .w_full()
                                        .pl(indent_px)
                                        .px_1()
                                        .rounded_sm()
                                        .bg(row_bg)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .child(
                                            div()
                                                .w(px(140.0))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(if row.is_valid {
                                                    theme.text_primary
                                                } else {
                                                    theme.danger
                                                })
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(if row.array_index > 0 {
                                                    format!("{} [{}]:", row.label, row.array_index)
                                                } else {
                                                    format!("{}:", row.label)
                                                }),
                                        )
                                        .child(if row.is_external_lo {
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("open-{}", row.id).into(),
                                                ))
                                                .cursor_pointer()
                                                .px_2p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(theme.pill_bg)
                                                .hover(|s| s.bg(theme.accent_soft))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.spawn_single_link(
                                                        &src_uri,
                                                        target_uri.clone(),
                                                        edge_label.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child("open")
                                                .into_any_element()
                                        } else {
                                            div()
                                                .flex_1()
                                                .text_color(theme.text_secondary)
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(match diff_hint {
                                                    Some(h) => format!("{} ({h})", row.value),
                                                    None => row.value.clone(),
                                                })
                                                .into_any_element()
                                        })
                                        .when_some(del_row, |r_el, del_row| {
                                            r_el.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("del-{}", del_row.id).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_1p5()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(theme.danger)
                                                    .text_color(theme.danger)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(n) = this.nodes.get_mut(&del_src) {
                                                            n.staged_changes.insert(
                                                                del_row.id.clone(),
                                                                StagedChange {
                                                                    op: StagedOp::Delete,
                                                                    parent_iri: del_row.parent_iri.clone(),
                                                                    predicate_iri: del_row.predicate_iri.clone(),
                                                                    label: del_row.label.clone(),
                                                                    datatype_iri: del_row.datatype_iri.clone(),
                                                                    old_value: del_row.value.clone(),
                                                                    new_value: String::new(),
                                                                    embedded_class: None,
                                                                },
                                                            );
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("×"),
                                            )
                                        })
                                })),
                        )
                        // Footer action toolbar (Events, Edit/Commit, Audit Trail, Revert, Remove Card)
                        .child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme.card_border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .when(!in_edit && !is_older, |b| {
                                            b.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("evt-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(theme.input_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.load_events_for_lo(
                                                            uri_events.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Events"),
                                            )
                                        })
                                        .when(!is_older, |b| {
                                            b.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("edit-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(if in_edit {
                                                        theme.accent
                                                    } else {
                                                        rgba(0x00000000)
                                                    })
                                                    .border_1()
                                                    .border_color(theme.input_border)
                                                    .text_color(if in_edit {
                                                        rgb(0xffffff)
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let commit = this
                                                            .nodes
                                                            .get(&uri_edit)
                                                            .map(|n| n.in_edit)
                                                            .unwrap_or(false);
                                                        if commit {
                                                            this.commit_staged_changes(
                                                                uri_edit.clone(),
                                                                cx,
                                                            );
                                                        } else if let Some(n) =
                                                            this.nodes.get_mut(&uri_edit)
                                                        {
                                                            n.in_edit = true;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(if in_edit {
                                                        "Commit PATCH"
                                                    } else {
                                                        "Edit"
                                                    }),
                                            )
                                        })
                                        .when(in_edit, |b| {
                                            b.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("rev-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(theme.input_border)
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(n) =
                                                            this.nodes.get_mut(&uri_revert)
                                                        {
                                                            n.in_edit = false;
                                                            n.staged_changes.clear();
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("Cancel"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .when(!in_edit, |b| {
                                            b.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("hist-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(theme.input_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.hub.selected_lo_uri =
                                                            Some(uri_history.clone());
                                                        this.history_mode =
                                                            HistoryViewMode::SelectedItem;
                                                        this.active_menu = Some(MenuTab::History);
                                                        cx.notify();
                                                    }))
                                                    .child("History"),
                                            )
                                            .child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("aud-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.accent)
                                                    .hover(|s| s.bg(theme.accent_hover))
                                                    .text_color(rgb(0xffffff))
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.history_mode =
                                                            HistoryViewMode::ServerAuditTrail;
                                                        this.active_menu = Some(MenuTab::History);
                                                        this.load_audit_trail(
                                                            uri_audit.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Audit"),
                                            )
                                        })
                                        .when(in_edit, |b| {
                                            b.child(
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("rm-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.danger)
                                                    .text_color(rgb(0xffffff))
                                                    .text_xs()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.remove_node(&uri_delete, cx);
                                                    }))
                                                    .child("Remove Card"),
                                            )
                                        }),
                                ),
                        )
                        .with_animation(anim_id, transition_200ms(), move |body, t| {
                            let cur_h = from_h + (to_h - from_h) * t;
                            body.max_h(px(cur_h)).overflow_hidden().opacity(t)
                        }),
                )
            })
    }
}
