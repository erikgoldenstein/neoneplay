use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnimationExt, AnyElement, App, Bounds, ClipboardItem, Context, Element, ElementId,
    GlobalElementId, InspectorElementId, InteractiveElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, PinchEvent, Pixels,
    Rems, ScrollEvent, ScrollSource, Styled, Window, canvas, div, point, prelude::*, px, rems, rgb,
    rgba,
};
use neoneplay_core::{
    CanvasPoint, FieldDiffKind, StagedOp, jsonld::is_valid_http_url,
};
use neoneplay_ontology::XSD_NS;

use crate::NeonePlayApp;
use crate::icons::{Icon, icon_px, icon_rem};
use crate::selectable_text::{clear_selection as clear_text_selection, selectable_text};
use crate::state::{
    CARD_WIDTH, CardDragState, ExpansionState, HEADER_HEIGHT, HistoryViewMode, LoNodeState,
    MarqueeSelection, MenuTab, compute_edge_geometry, compute_floating_edge_anchors,
    compute_self_loop_anchors, fit_viewport_to_nodes, format_display_value, is_rect_in_viewport,
    match_loaded_node_full_text, nodes_intersecting_screen_rect, quantize_rem_size_px,
    sanitize_viewport, search_pulse_intensity, short_iri_name, short_uri_tail, zoom_viewport_at,
};
use crate::theme::{lerp_rgba, parse_hex_color, transition_200ms};

/// Convert a 1x-zoom pixel measurement into `Rems` so it scales proportionally
/// inside `RemSizeScope` (where `1rem = 16.0 * viewport.zoom`).
#[inline]
fn r(px_at_1x: f32) -> Rems {
    rems(px_at_1x / 16.0)
}

type CardHeightMap = Rc<RefCell<HashMap<String, f32>>>;

struct CardMeasure {
    uri: String,
    heights: CardHeightMap,
}

/// Wrapper element that scales all `rems(...)` layout, typography, padding, gaps,
/// and border radii inside its subtree proportionally to `viewport.zoom`, and
/// optionally measures the exact rendered world-space height of a card during
/// `prepaint` so floating edges and the minimap stay pixel-exact.
struct RemSizeScope {
    rem_size: Pixels,
    zoom: f32,
    measure: Option<CardMeasure>,
    child: AnyElement,
}

impl RemSizeScope {
    fn scaled(zoom: f32, child: impl IntoElement) -> Self {
        Self {
            rem_size: px(quantize_rem_size_px(zoom)),
            zoom,
            measure: None,
            child: child.into_any_element(),
        }
    }

    fn measured_card(
        zoom: f32,
        uri: String,
        heights: CardHeightMap,
        measure_enabled: bool,
        child: impl IntoElement,
    ) -> Self {
        Self {
            rem_size: px(quantize_rem_size_px(zoom)),
            zoom,
            measure: measure_enabled.then_some(CardMeasure { uri, heights }),
            child: child.into_any_element(),
        }
    }
}

impl Element for RemSizeScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout_id = window.with_rem_size(Some(self.rem_size), |window| {
            self.child.request_layout(window, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(ref m) = self.measure {
            let h_px: f32 = bounds.size.height.into();
            if h_px > 4.0 && self.zoom > 0.05 {
                let world_h = (h_px / self.zoom).max(60.0);
                let mut map = m.heights.borrow_mut();
                let prev = map.get(&m.uri).copied().unwrap_or(0.0);
                if (prev - world_h).abs() > 1.5 {
                    map.insert(m.uri.clone(), world_h);
                    window.request_animation_frame();
                }
            }
        }
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.paint(window, cx);
        });
    }
}

/// Draw a filled circular dot using a single rounded GPU quad (no CPU polygon tessellation).
#[inline]
fn paint_filled_dot(window: &mut Window, cx: f32, cy: f32, radius: f32, color: gpui::Rgba) {
    let d = radius * 2.0;
    let mut quad = gpui::fill(
        gpui::Bounds {
            origin: point(px(cx - radius), px(cy - radius)),
            size: gpui::size(px(d), px(d)),
        },
        color,
    );
    quad.corner_radii = gpui::Corners::all(px(radius));
    window.paint_quad(quad);
}

impl NeonePlayApp {
    fn node_world_height(&self, uri: &str, node: &LoNodeState) -> f32 {
        let is_adding = self.card_editor.adding_on_card.as_deref() == Some(uri);
        self.measured_card_heights
            .borrow()
            .get(uri)
            .copied()
            .unwrap_or_else(|| node.estimated_card_height(is_adding))
    }

    /// Full-viewport infinite dotted canvas with true proportional zoom, mouse-anchored
    /// scroll & pinch zoom, pixel-accurate GPU bezier edges with tangent-aligned arrowheads,
    /// z-ordered `LOCard` nodes with inline property editing/adding, zoom controls, and MiniMap.
    pub fn render_canvas(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let viewport = sanitize_viewport(self.viewport);
        let vp_size = window.viewport_size();
        let vw: f32 = vp_size.width.into();
        let vh: f32 = vp_size.height.into();
        self.last_viewport_size.set((vw, vh));
        const CULL_MARGIN: f32 = 120.0;

        let modal_open = self.active_menu.is_some() || self.closing_menu.is_some();
        let search_filter = if modal_open {
            String::new()
        } else {
            self.search_input.read(cx).text().trim().to_lowercase()
        };
        let filter_active = !search_filter.is_empty()
            && !search_filter.starts_with('/')
            && !is_valid_http_url(&search_filter);
        let selected_lo_uri = self.hub.selected_lo_uri.as_deref();

        // Group parallel / bidirectional edges between the same unordered pair of cards
        // so their curves and labels separate cleanly instead of colliding.
        let mut pair_totals: HashMap<(&str, &str), usize> = HashMap::new();
        for edge in &self.edges {
            if self.nodes.contains_key(&edge.source) && self.nodes.contains_key(&edge.target) {
                let pair = if edge.source <= edge.target {
                    (edge.source.as_str(), edge.target.as_str())
                } else {
                    (edge.target.as_str(), edge.source.as_str())
                };
                *pair_totals.entry(pair).or_insert(0) += 1;
            }
        }
        let mut pair_seen: HashMap<(&str, &str), usize> = HashMap::new();

        // Precompute floating edge geometry — culled to edges intersecting the viewport
        let edge_draw_list: Vec<_> = self
            .edges
            .iter()
            .filter_map(|edge| {
                let src = self.nodes.get(&edge.source)?;
                let dst = self.nodes.get(&edge.target)?;
                let src_h = self.node_world_height(&edge.source, src);
                let dst_h = self.node_world_height(&edge.target, dst);
                let pair = if edge.source <= edge.target {
                    (edge.source.as_str(), edge.target.as_str())
                } else {
                    (edge.target.as_str(), edge.source.as_str())
                };
                let total = pair_totals.get(&pair).copied().unwrap_or(1);
                let idx = *pair_seen.entry(pair).or_insert(0);
                pair_seen.insert(pair, idx + 1);
                let parallel_slot = if total > 1 {
                    // Canonical world-space lane index (no sign flip!) so mutual A->B and B->A
                    // arrows sit neatly parallel / stacked above each other instead of coinciding.
                    idx as f32 - (total as f32 - 1.0) * 0.5
                } else {
                    0.0
                };

                let anchors = if edge.source == edge.target {
                    compute_self_loop_anchors(src.position, CARD_WIDTH, src_h)
                } else {
                    compute_floating_edge_anchors(
                        src.position,
                        CARD_WIDTH,
                        src_h,
                        dst.position,
                        CARD_WIDTH,
                        dst_h,
                    )
                };
                let geom = compute_edge_geometry(anchors, viewport, parallel_slot, total);

                let (min_x, min_y, max_x, max_y) = geom.cull_bounds;
                if !is_rect_in_viewport(
                    min_x,
                    min_y,
                    max_x - min_x,
                    max_y - min_y,
                    vw,
                    vh,
                    CULL_MARGIN,
                ) {
                    return None;
                }
                let is_active = selected_lo_uri == Some(edge.source.as_str())
                    || selected_lo_uri == Some(edge.target.as_str());
                Some((geom, edge.label.clone().unwrap_or_default(), is_active))
            })
            .collect();

        let edge_stroke = theme.edge_stroke;
        let edge_active_stroke = theme.accent;
        let dot_color = theme.dot_color;

        // Viewport-culled, proportionally scaled, dead-center edge label pills
        let show_edge_labels = viewport.zoom >= 0.42;
        let visible_edge_labels: Vec<_> = if show_edge_labels {
            edge_draw_list
                .iter()
                .filter_map(|(geom, label, is_active)| {
                    if label.is_empty() {
                        return None;
                    }
                    let (mx, my) = geom.label_pos;
                    let wrap_w = (260.0 * viewport.zoom).max(96.0);
                    let pill_h = 22.0 * viewport.zoom;
                    if !is_rect_in_viewport(
                        mx - wrap_w * 0.5,
                        my - pill_h * 0.5,
                        wrap_w,
                        pill_h,
                        vw,
                        vh,
                        CULL_MARGIN,
                    ) {
                        return None;
                    }
                    let pill = div()
                        .absolute()
                        .left(px(mx - wrap_w * 0.5))
                        .top(px(my - pill_h * 0.5))
                        .w(px(wrap_w))
                        .h(px(pill_h))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(
                            div()
                                .max_w(r(240.0))
                                .h(r(22.0))
                                .px_2()
                                .rounded_full()
                                .bg(if *is_active {
                                    theme.accent_soft
                                } else {
                                    theme.card_bg
                                })
                                .border(px((1.0 * viewport.zoom).clamp(0.75, 2.0)))
                                .border_color(if *is_active {
                                    theme.accent_border
                                } else {
                                    theme.card_border
                                })
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if *is_active {
                                    theme.accent_text
                                } else {
                                    theme.text_secondary
                                })
                                .truncate()
                                .child(label.clone()),
                        );
                    Some(RemSizeScope::scaled(viewport.zoom, pill))
                })
                .collect()
        } else {
            Vec::new()
        };

        // Pre-parse configured server colors once per frame instead of per card & minimap item
        let server_styles: Vec<(&neoneplay_auth::ServerConfig, gpui::Rgba)> = self
            .config
            .servers
            .iter()
            .map(|s| (s, parse_hex_color(&s.color)))
            .collect();

        // Z-ordered, viewport-culled LOCard nodes (active/dragged cards render on top!)
        let mut node_order: Vec<(u64, &str)> = self
            .nodes
            .iter()
            .map(|(uri, n)| (n.z_index, uri.as_str()))
            .collect();
        node_order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));

        let is_empty_canvas = node_order.is_empty();
        let is_interacting = self.dragging_node.is_some() || self.panning_canvas.is_some();
        let card_elements: Vec<_> = node_order
            .iter()
            .filter_map(|(_, uri)| {
                let node = self.nodes.get(*uri)?;
                let sx = node.position.x * viewport.zoom + viewport.x;
                let sy = node.position.y * viewport.zoom + viewport.y;
                let scaled_w = CARD_WIDTH * viewport.zoom;
                // Conservative cull height when unmeasured so expanded cards above the viewport aren't skipped
                let is_measured = self.measured_card_heights.borrow().contains_key(*uri);
                let cull_world_h = self.node_world_height(uri, node)
                    + if is_measured { 0.0 } else { 140.0 };
                let scaled_h = cull_world_h * viewport.zoom;
                let is_dragging = self
                    .dragging_node
                    .as_ref()
                    .is_some_and(|d| d.initial_positions.iter().any(|(u, _)| u == *uri));
                if !is_dragging
                    && !is_rect_in_viewport(sx, sy, scaled_w, scaled_h, vw, vh, CULL_MARGIN)
                {
                    return None;
                }
                let org_name = server_styles
                    .iter()
                    .find(|(s, _)| s.matches_uri(&node.uri))
                    .map(|(s, _)| s.org_name.as_str())
                    .unwrap_or(node.host_fallback_cached.as_str());
                let highlighted = filter_active
                    && match_loaded_node_full_text(node, org_name, &search_filter).is_some();
                let card_el = self.render_lo_card(
                    node,
                    highlighted,
                    is_interacting,
                    &server_styles,
                    cx,
                );
                Some(
                    RemSizeScope::measured_card(
                        viewport.zoom,
                        node.uri.clone(),
                        self.measured_card_heights.clone(),
                        !is_interacting,
                        card_el,
                    )
                    .into_any_element(),
                )
            })
            .collect();

        // Paint data for canvas background dots + bezier edges + filled arrowheads
        let paint_edges: Vec<_> = edge_draw_list
            .iter()
            .map(|(geom, _, is_active)| (*geom, *is_active))
            .collect();

        let zoom_pct = (viewport.zoom * 100.0).round() as i32;

        div()
            .id("neoneplay-canvas")
            .relative()
            .size_full()
            .bg(theme.canvas_bg)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.active_menu.is_some() || this.closing_menu.is_some() {
                        return;
                    }
                    this.root_focus_handle.focus(window, cx);
                    clear_text_selection();
                    this.viewport_anim_gen = this.viewport_anim_gen.wrapping_add(1);
                    this.search_results_dismissed = true;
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
                            this.record_undo_snapshot("Add card");
                            this.add_and_fetch_lo(uri, world, cx);
                            this.search_input.update(cx, |inp, cx| inp.set_value("", cx));
                        }
                    } else {
                        let start_marquee = match this.config.canvas_drag_mode {
                            neoneplay_storage::CanvasDragMode::PanDefaultShiftSelect => {
                                event.modifiers.shift
                            }
                            neoneplay_storage::CanvasDragMode::SelectDefault => {
                                !(event.modifiers.alt
                                    || event.modifiers.control
                                    || event.modifiers.platform)
                            }
                        };
                        if start_marquee {
                            let additive = match this.config.canvas_drag_mode {
                                neoneplay_storage::CanvasDragMode::PanDefaultShiftSelect => {
                                    event.modifiers.control || event.modifiers.platform
                                }
                                neoneplay_storage::CanvasDragMode::SelectDefault => {
                                    event.modifiers.shift
                                }
                            };
                            let base_selection = if additive {
                                this.hub.selected_nodes.clone()
                            } else {
                                std::collections::HashSet::new()
                            };
                            this.marquee_selection = Some(MarqueeSelection {
                                start_screen: (mx, my),
                                current_screen: (mx, my),
                                base_selection,
                            });
                        } else {
                            this.panning_canvas =
                                Some((mx - this.viewport.x, my - this.viewport.y));
                            this.pan_start_screen = Some((mx, my));
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.active_menu.is_some() || this.closing_menu.is_some() {
                        return;
                    }
                    this.root_focus_handle.focus(window, cx);
                    clear_text_selection();
                    this.viewport_anim_gen = this.viewport_anim_gen.wrapping_add(1);
                    let mx: f32 = event.position.x.into();
                    let my: f32 = event.position.y.into();
                    this.panning_canvas = Some((mx - this.viewport.x, my - this.viewport.y));
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.active_menu.is_some() || this.closing_menu.is_some() {
                        return;
                    }
                    this.root_focus_handle.focus(window, cx);
                    clear_text_selection();
                    this.viewport_anim_gen = this.viewport_anim_gen.wrapping_add(1);
                    let mx: f32 = event.position.x.into();
                    let my: f32 = event.position.y.into();
                    this.panning_canvas = Some((mx - this.viewport.x, my - this.viewport.y));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let mx: f32 = event.position.x.into();
                let my: f32 = event.position.y.into();
                if let Some(drag) = this.dragging_node.clone() {
                    let cur_wx = (mx - this.viewport.x) / this.viewport.zoom;
                    let cur_wy = (my - this.viewport.y) / this.viewport.zoom;
                    let dx = cur_wx - drag.start_world.x;
                    let dy = cur_wy - drag.start_world.y;
                    for (uri, init_pos) in drag.initial_positions {
                        if let Some(node) = this.nodes.get_mut(&uri) {
                            node.position.x = init_pos.x + dx;
                            node.position.y = init_pos.y + dy;
                        }
                    }
                    cx.notify();
                } else if let Some(ref mut marquee) = this.marquee_selection {
                    marquee.current_screen = (mx, my);
                    let rect = marquee.screen_rect();
                    let base = marquee.base_selection.clone();
                    let is_drag = marquee.is_drag();
                    if is_drag {
                        let heights = this.measured_card_heights.borrow();
                        let mut next_sel = base;
                        for uri in nodes_intersecting_screen_rect(
                            &this.nodes,
                            &heights,
                            this.card_editor.adding_on_card.as_deref(),
                            this.viewport,
                            rect,
                        ) {
                            next_sel.insert(uri);
                        }
                        this.hub.selected_nodes = next_sel;
                    }
                    cx.notify();
                } else if let Some((start_x, start_y)) = this.panning_canvas {
                    this.viewport.x = mx - start_x;
                    this.viewport.y = my - start_y;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    let mut changed = false;
                    if let Some(marquee) = this.marquee_selection.take() {
                        if !marquee.is_drag() && marquee.base_selection.is_empty() {
                            if !this.hub.selected_nodes.is_empty() {
                                this.hub.selected_nodes.clear();
                            }
                        }
                        changed = true;
                    }
                    if let Some((sx, sy)) = this.pan_start_screen.take() {
                        let mx: f32 = event.position.x.into();
                        let my: f32 = event.position.y.into();
                        if (mx - sx).abs() < 4.0 && (my - sy).abs() < 4.0 {
                            if !this.hub.selected_nodes.is_empty()
                                || this.hub.selected_lo_uri.is_some()
                            {
                                this.hub.selected_nodes.clear();
                                this.hub.selected_lo_uri = None;
                                changed = true;
                            }
                        }
                    }
                    if let Some(drag) = this.dragging_node.take() {
                        let moved = drag.initial_positions.iter().any(|(u, init)| {
                            this.nodes.get(u).is_some_and(|n| {
                                (n.position.x - init.x).abs() >= 1.0
                                    || (n.position.y - init.y).abs() >= 1.0
                            })
                        });
                        if moved {
                            let desc = if drag.initial_positions.len() > 1 {
                                format!("Move {} cards", drag.initial_positions.len())
                            } else {
                                "Move card".to_string()
                            };
                            this.record_undo_snapshot_with_positions(desc, &drag.initial_positions);
                        }
                        this.persist_config();
                        changed = true;
                    }
                    if this.panning_canvas.take().is_some() {
                        this.persist_config();
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _event: &MouseUpEvent, _, cx| {
                    if this.panning_canvas.take().is_some() {
                        this.persist_config();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _event: &MouseUpEvent, _, cx| {
                    if this.panning_canvas.take().is_some() {
                        this.persist_config();
                        cx.notify();
                    }
                }),
            )
            // Smooth mouse-cursor-anchored multiplicative zoom for pointer wheel/trackpad,
            // and natural panning for touchscreen scroll gestures!
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if this.active_menu.is_some() || this.closing_menu.is_some() {
                    return;
                }
                this.viewport_anim_gen = this.viewport_anim_gen.wrapping_add(1);
                if event.source == ScrollSource::Touch {
                    let (dx, dy) = match event.delta {
                        gpui::ScrollDelta::Lines(p) => (p.x * 24.0, p.y * 24.0),
                        gpui::ScrollDelta::Pixels(p) => (p.x.into(), p.y.into()),
                    };
                    if dx.is_finite() && dy.is_finite() {
                        this.viewport = sanitize_viewport(this.viewport);
                        this.viewport.x += dx;
                        this.viewport.y += dy;
                        this.schedule_viewport_persist(cx);
                        cx.notify();
                    }
                    return;
                }

                let mx: f32 = event.position.x.into();
                let my: f32 = event.position.y.into();
                let raw_step = match event.delta {
                    gpui::ScrollDelta::Lines(p) => p.y * 0.12,
                    gpui::ScrollDelta::Pixels(p) => {
                        let py: f32 = p.y.into();
                        py * 0.0028
                    }
                };
                if !raw_step.is_finite() || raw_step.abs() < 1e-5 {
                    return;
                }
                let factor = raw_step.clamp(-0.6, 0.6).exp();
                if zoom_viewport_at(&mut this.viewport, mx, my, factor) {
                    this.schedule_viewport_persist(cx);
                    cx.notify();
                }
            }))
            // Native trackpad pinch-to-zoom anchored at pinch center
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                if this.active_menu.is_some() || this.closing_menu.is_some() {
                    return;
                }
                this.viewport_anim_gen = this.viewport_anim_gen.wrapping_add(1);
                if !event.delta.is_finite() || event.delta.abs() < 1e-5 {
                    return;
                }
                let mx: f32 = event.position.x.into();
                let my: f32 = event.position.y.into();
                let factor = (1.0 + event.delta).clamp(0.5, 2.0);
                if zoom_viewport_at(&mut this.viewport, mx, my, factor) {
                    this.schedule_viewport_persist(cx);
                    cx.notify();
                }
            }))
            // Layer 1: GPU-painted hairline grid + batched cubic Bézier edges + filled dart arrowheads
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let bw: f32 = bounds.size.width.into();
                        let bh: f32 = bounds.size.height.into();
                        let bx: f32 = bounds.origin.x.into();
                        let by: f32 = bounds.origin.y.into();

                        if !modal_open && viewport.zoom.is_finite() && viewport.zoom > 0.0 {
                            // Hairline grid lines (~60 quads total vs thousands of individual dot quads)
                            let mut step = 36.0 * viewport.zoom;
                            while step < 28.0 {
                                step *= 2.0;
                            }
                            while step > 96.0 {
                                step *= 0.5;
                            }
                            let line_color = gpui::Rgba {
                                r: dot_color.r,
                                g: dot_color.g,
                                b: dot_color.b,
                                a: dot_color.a * 0.45,
                            };
                            let ox = viewport.x.rem_euclid(step);
                            let oy = viewport.y.rem_euclid(step);

                            let mut x = ox;
                            while x < bw {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds {
                                        origin: point(px(bx + x), px(by)),
                                        size: gpui::size(px(1.0), px(bh)),
                                    },
                                    line_color,
                                ));
                                x += step;
                            }
                            let mut y = oy;
                            while y < bh {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds {
                                        origin: point(px(bx), px(by + y)),
                                        size: gpui::size(px(bw), px(1.0)),
                                    },
                                    line_color,
                                ));
                                y += step;
                            }
                        }

                        // Batch edge strokes and filled dart arrowheads by active state (at most 4 GPU paths!)
                        if let Some((first_geom, _)) = paint_edges.first() {
                            let base_w = first_geom.stroke_width;
                            let mut inactive_strokes = PathBuilder::stroke(px(base_w));
                            let mut active_strokes = PathBuilder::stroke(px(base_w * 1.2));
                            let mut inactive_arrows = PathBuilder::fill();
                            let mut active_arrows = PathBuilder::fill();
                            let mut has_inactive = false;
                            let mut has_active = false;

                            for (geom, is_active) in &paint_edges {
                                let p0 = point(px(bx + geom.p0.0), px(by + geom.p0.1));
                                let c1 = point(px(bx + geom.ctrl1.0), px(by + geom.ctrl1.1));
                                let c2 = point(px(bx + geom.ctrl2.0), px(by + geom.ctrl2.1));
                                let end =
                                    point(px(bx + geom.line_end.0), px(by + geom.line_end.1));
                                let dart = [
                                    point(px(bx + geom.tip.0), px(by + geom.tip.1)),
                                    point(px(bx + geom.arrow_left.0), px(by + geom.arrow_left.1)),
                                    point(
                                        px(bx + geom.arrow_notch.0),
                                        px(by + geom.arrow_notch.1),
                                    ),
                                    point(px(bx + geom.arrow_right.0), px(by + geom.arrow_right.1)),
                                ];

                                let color = if *is_active {
                                    has_active = true;
                                    active_strokes.move_to(p0);
                                    active_strokes.cubic_bezier_to(end, c1, c2);
                                    active_arrows.add_polygon(&dart, true);
                                    edge_active_stroke
                                } else {
                                    has_inactive = true;
                                    inactive_strokes.move_to(p0);
                                    inactive_strokes.cubic_bezier_to(end, c1, c2);
                                    inactive_arrows.add_polygon(&dart, true);
                                    edge_stroke
                                };

                                // Crisp source anchor dot (single rounded GPU quad)
                                paint_filled_dot(
                                    window,
                                    bx + geom.p0.0,
                                    by + geom.p0.1,
                                    geom.dot_radius,
                                    color,
                                );
                            }

                            if has_inactive {
                                if let Ok(path) = inactive_strokes.build() {
                                    window.paint_path(path, edge_stroke);
                                }
                                if let Ok(path) = inactive_arrows.build() {
                                    window.paint_path(path, edge_stroke);
                                }
                            }
                            if has_active {
                                if let Ok(path) = active_strokes.build() {
                                    window.paint_path(path, edge_active_stroke);
                                }
                                if let Ok(path) = active_arrows.build() {
                                    window.paint_path(path, edge_active_stroke);
                                }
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
                                .rounded_2xl()
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .shadow_lg()
                                .max_w(px(460.0))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child("Welcome to NE:ONE Play"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.text_secondary)
                                        .child("Paste any ONE Record Logistics Object URI into the search bar above to inspect its graph, or configure your NE:ONE servers to create and edit objects live."),
                                )
                                .child(
                                    div()
                                        .pt_1()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("empty-open-servers")
                                                .cursor_pointer()
                                                .px_4()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .text_color(rgb(0xffffff))
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_menu(MenuTab::Servers, cx);
                                                }))
                                                .child("Configure Servers"),
                                        )
                                        .child(
                                            div()
                                                .id("empty-create-lo")
                                                .cursor_pointer()
                                                .px_4()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(theme.pill_bg)
                                                .border_1()
                                                .border_color(theme.card_border)
                                                .hover(|s| s.bg(theme.card_border))
                                                .text_color(theme.text_primary)
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_menu(MenuTab::Create, cx);
                                                }))
                                                .child("Create Logistics Object"),
                                        ),
                                ),
                        ),
                )
            })
            // Layer 4: Proportionally scaled, z-ordered LOCard nodes
            .children(card_elements)
            // Layer 4.5: Marquee multi-selection rectangle overlay
            .when_some(
                self.marquee_selection
                    .as_ref()
                    .filter(|m| m.is_drag())
                    .map(|m| m.screen_rect()),
                |el, (mx, my, mw, mh)| {
                    el.child(
                        div()
                            .absolute()
                            .left(px(mx))
                            .top(px(my))
                            .w(px(mw))
                            .h(px(mh))
                            .rounded_sm()
                            .bg(rgba(0x7c3aed24))
                            .border_1()
                            .border_color(theme.accent),
                    )
                },
            )
            // Layer 5: Bottom-left Zoom & Fit Controls (center-anchored zoom!)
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
                    .items_center()
                    .gap_0p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .id("zoom-in")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(28.0))
                            .rounded_lg()
                            .hover(|s| s.bg(theme.pill_bg))
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if zoom_viewport_at(
                                    &mut this.viewport,
                                    vw * 0.5,
                                    vh * 0.5,
                                    1.2,
                                ) {
                                    this.persist_config();
                                    cx.notify();
                                }
                            }))
                            .child(icon_px(Icon::Plus, 14.0, theme.text_primary)),
                    )
                    .child(
                        div()
                            .id("zoom-reset")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(24.0))
                            .rounded_md()
                            .hover(|s| s.bg(theme.pill_bg))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let cur_zoom = sanitize_viewport(this.viewport).zoom;
                                let factor = 1.0 / cur_zoom;
                                if zoom_viewport_at(
                                    &mut this.viewport,
                                    vw * 0.5,
                                    vh * 0.5,
                                    factor,
                                ) {
                                    this.persist_config();
                                    cx.notify();
                                }
                            }))
                            .child(format!("{zoom_pct}%")),
                    )
                    .child(
                        div()
                            .id("zoom-out")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(28.0))
                            .rounded_lg()
                            .hover(|s| s.bg(theme.pill_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if zoom_viewport_at(
                                    &mut this.viewport,
                                    vw * 0.5,
                                    vh * 0.5,
                                    1.0 / 1.2,
                                ) {
                                    this.persist_config();
                                    cx.notify();
                                }
                            }))
                            .child(icon_px(Icon::Minus, 14.0, theme.text_primary)),
                    )
                    .when(!self.nodes.is_empty(), |el| {
                        el.child(div().w(px(28.0)).h(px(1.0)).my_0p5().bg(theme.card_border))
                            .child(
                                div()
                                    .id("zoom-fit")
                                    .cursor_pointer()
                                    .w(px(40.0))
                                    .h(px(26.0))
                                    .rounded_lg()
                                    .hover(|s| s.bg(theme.pill_bg))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next_vp = {
                                            let heights = this.measured_card_heights.borrow();
                                            fit_viewport_to_nodes(
                                                &this.nodes,
                                                &heights,
                                                this.card_editor.adding_on_card.as_deref(),
                                                vw,
                                                vh,
                                            )
                                        };
                                        this.viewport = next_vp;
                                        this.persist_config();
                                        cx.notify();
                                    }))
                                    .child("Fit"),
                            )
                    }),
            )
            // Layer 6: Auto-fitted interactive MiniMap with live viewport lens
            .when(!self.nodes.is_empty(), |el| {
                el.child(self.render_minimap(vw, vh, &server_styles, cx))
            })
    }

    fn render_minimap(
        &self,
        vw: f32,
        vh: f32,
        server_styles: &[(&neoneplay_auth::ServerConfig, gpui::Rgba)],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let viewport = self.viewport;
        const MAP_W: f32 = 176.0;
        const MAP_H: f32 = 112.0;
        const PAD: f32 = 10.0;

        // World bounds = union of all nodes AND current visible viewport
        let vp_min_x = -viewport.x / viewport.zoom;
        let vp_min_y = -viewport.y / viewport.zoom;
        let vp_max_x = (vw - viewport.x) / viewport.zoom;
        let vp_max_y = (vh - viewport.y) / viewport.zoom;

        let mut min_x = vp_min_x;
        let mut min_y = vp_min_y;
        let mut max_x = vp_max_x;
        let mut max_y = vp_max_y;

        let mut mini_nodes = Vec::with_capacity(self.nodes.len());
        for (uri, n) in &self.nodes {
            let h = self.node_world_height(uri, n);
            min_x = min_x.min(n.position.x);
            min_y = min_y.min(n.position.y);
            max_x = max_x.max(n.position.x + CARD_WIDTH);
            max_y = max_y.max(n.position.y + h);
            let color = server_styles
                .iter()
                .find(|(s, _)| s.matches_uri(uri))
                .map(|(_, c)| *c)
                .unwrap_or(theme.accent);
            mini_nodes.push((n.position.x, n.position.y, CARD_WIDTH, h, color));
        }

        let span_x = (max_x - min_x).max(400.0);
        let span_y = (max_y - min_y).max(260.0);
        let scale = ((MAP_W - PAD * 2.0) / span_x).min((MAP_H - PAD * 2.0) / span_y);
        let draw_w = span_x * scale;
        let draw_h = span_y * scale;
        let off_x = (MAP_W - draw_w) * 0.5;
        let off_y = (MAP_H - draw_h) * 0.5;

        let to_map = move |wx: f32, wy: f32| -> (f32, f32) {
            (off_x + (wx - min_x) * scale, off_y + (wy - min_y) * scale)
        };

        let (vx0, vy0) = to_map(vp_min_x, vp_min_y);
        let (vx1, vy1) = to_map(vp_max_x, vp_max_y);
        let lens_x = vx0.clamp(2.0, MAP_W - 10.0);
        let lens_y = vy0.clamp(2.0, MAP_H - 10.0);
        let lens_w = (vx1 - vx0).clamp(10.0, MAP_W - lens_x - 2.0);
        let lens_h = (vy1 - vy0).clamp(8.0, MAP_H - lens_y - 2.0);

        div()
            .id("canvas-minimap")
            .absolute()
            .bottom_4()
            .right_4()
            .w(px(MAP_W))
            .h(px(MAP_H))
            .rounded_xl()
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.card_border)
            .shadow_md()
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    // Pan viewport center toward the clicked minimap location
                    let vp_sz = window.viewport_size();
                    let cur_vw: f32 = vp_sz.width.into();
                    let cur_vh: f32 = vp_sz.height.into();
                    let click_x: f32 = event.position.x.into();
                    let click_y: f32 = event.position.y.into();
                    let local_x = click_x - (cur_vw - 16.0 - MAP_W);
                    let local_y = click_y - (cur_vh - 16.0 - MAP_H);
                    let world_x = min_x + (local_x - off_x) / scale;
                    let world_y = min_y + (local_y - off_y) / scale;
                    this.viewport.x = cur_vw * 0.5 - world_x * this.viewport.zoom;
                    this.viewport.y = (cur_vh + HEADER_HEIGHT) * 0.5 - world_y * this.viewport.zoom;
                    this.persist_config();
                    cx.notify();
                }),
            )
            // Scaled node thumbnails
            .children(mini_nodes.into_iter().map(move |(nx, ny, nw, nh, color)| {
                let (mx, my) = to_map(nx, ny);
                let mw = (nw * scale).max(6.0);
                let mh = (nh * scale).max(4.0);
                div()
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(mw))
                    .h(px(mh))
                    .rounded_xs()
                    .bg(color)
            }))
            // Live viewport rectangle lens
            .child(
                div()
                    .absolute()
                    .left(px(lens_x))
                    .top(px(lens_y))
                    .w(px(lens_w))
                    .h(px(lens_h))
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.accent)
                    .bg(rgba(0x7c3aed1a)),
            )
    }

    /// Clean, proportionally-scaled `LOCard` component following Refactoring UI principles:
    /// - All controls live cleanly inside the rounded card frame (no awkwardly hanging side blobs).
    /// - Crisp text truncation (`min_w_0` + `truncate()`) in compact views, full wrapping when expanded.
    /// - Clean embedded object section headers (no raw `_:b1` blank-node IDs) & CodeList short codes.
    /// - Full inline Edit mode: edit existing values, stage deletes with undo, and add new properties
    ///   from the active ONE Record ontology (plus custom properties & CodeList pickers).
    fn render_lo_card(
        &self,
        node: &LoNodeState,
        highlighted: bool,
        is_interacting: bool,
        server_styles: &[(&neoneplay_auth::ServerConfig, gpui::Rgba)],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let matched_server = server_styles
            .iter()
            .find(|(s, _)| s.matches_uri(&node.uri));
        let stripe_color = matched_server
            .map(|(_, c)| *c)
            .unwrap_or(theme.accent);
        let org_name = matched_server
            .map(|(s, _)| s.org_name.clone())
            .unwrap_or_else(|| node.host_fallback_cached.clone());

        let sx = node.position.x * self.viewport.zoom + self.viewport.x;
        let sy = node.position.y * self.viewport.zoom + self.viewport.y;
        let is_selected = self.hub.selected_nodes.contains(&node.uri);
        let is_focused_card = self.hub.selected_lo_uri.as_deref() == Some(node.uri.as_str());

        let uri_arc: Arc<str> = Arc::from(node.uri.as_str());
        let uri_card_focus = uri_arc.clone();
        let uri_drag = uri_arc.clone();
        let uri_copy = uri_arc.clone();
        let uri_expand = uri_arc.clone();
        let uri_links = uri_arc.clone();
        let uri_reload = uri_arc.clone();
        let uri_events = uri_arc.clone();
        let uri_edit = uri_arc.clone();
        let uri_revert = uri_arc.clone();
        let uri_delete = uri_arc.clone();
        let uri_delete_err = uri_arc.clone();
        let uri_audit = uri_arc.clone();
        let uri_history = uri_arc.clone();
        let uri_history_rev = uri_arc.clone();
        let uri_history_diff = uri_arc.clone();
        let uri_select = uri_arc.clone();
        let uri_add_toggle = uri_arc.clone();
        let diff_count = node.last_diffs.len();
        let staged_count = node.staged_changes.len();

        let type_name = node.type_short_name().to_string();
        let rev_label = node
            .response
            .as_ref()
            .and_then(|r| r.revision.or(r.latest_revision))
            .map(|r| {
                if node.is_older_revision() {
                    format!("v{r} · old")
                } else {
                    format!("v{r}")
                }
            });
        let last_mod_short = node.last_mod_short_cached.clone();
        let link_count = node.links.len();
        let is_older = node.is_older_revision();
        let expansion = node.expansion;
        let in_edit = node.in_edit;
        let is_adding_here = self.card_editor.adding_on_card.as_deref() == Some(node.uri.as_str());

        let border_color = if highlighted {
            theme.warning
        } else if in_edit || is_selected {
            theme.accent
        } else if is_focused_card {
            theme.accent_border
        } else {
            theme.card_border
        };

        let border_w = if highlighted || is_selected || in_edit {
            px((2.0 * self.viewport.zoom).clamp(1.25, 3.25))
        } else {
            px((1.0 * self.viewport.zoom).clamp(0.75, 2.25))
        };

        div()
            .id(ElementId::Name(format!("card-{}", node.uri).into()))
            .absolute()
            .left(px(sx))
            .top(px(sy))
            .w(r(CARD_WIDTH))
            .rounded_xl()
            .bg(theme.card_bg)
            .border(border_w)
            .border_color(border_color)
            .when(is_interacting, |el| el.shadow_sm())
            .when(!is_interacting, |el| el.shadow_md())
            .overflow_hidden()
            // Never let clicks inside a card pan the canvas underneath; clicking selects the card
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.root_focus_handle.focus(window, cx);
                    clear_text_selection();
                    let moved_front = this.bring_node_to_front(&uri_card_focus);
                    let mut changed_sel =
                        this.hub.selected_lo_uri.as_deref() != Some(uri_card_focus.as_ref());
                    this.hub.selected_lo_uri = Some(uri_card_focus.to_string());
                    if event.modifiers.shift {
                        if !this.hub.selected_nodes.remove(uri_card_focus.as_ref()) {
                            this.hub.selected_nodes.insert(uri_card_focus.to_string());
                        }
                        changed_sel = true;
                    } else if !(this.hub.selected_nodes.len() == 1
                        && this.hub.selected_nodes.contains(uri_card_focus.as_ref()))
                    {
                        this.hub.selected_nodes.clear();
                        this.hub.selected_nodes.insert(uri_card_focus.to_string());
                        changed_sel = true;
                    }
                    if moved_front || changed_sel {
                        cx.notify();
                    }
                }),
            )
            // Card Header (drag handle + double-click to expand/collapse; softly pulses 2s on header search match)
            .child({
                let header_base_bg = if node.error.is_some() {
                    theme.card_error_bg
                } else {
                    theme.card_header_bg
                };
                let header_pulse_seq = self
                    .search_line_highlight
                    .as_ref()
                    .filter(|h| h.uri == node.uri && h.row_id.is_none())
                    .map(|h| h.seq);
                let pulse_tint = gpui::Rgba {
                    r: theme.accent.r,
                    g: theme.accent.g,
                    b: theme.accent.b,
                    a: if theme.dark { 0.24 } else { 0.16 },
                };

                let header_el = div()
                    .id(ElementId::Name(format!("hdr-{}", node.uri).into()))
                    .w_full()
                    .bg(header_base_bg)
                    .when(expansion != ExpansionState::Closed, |el| {
                        el.border_b_1().border_color(theme.card_border)
                    })
                    .flex()
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.root_focus_handle.focus(window, cx);
                            this.bring_node_to_front(&uri_drag);
                            this.hub.selected_lo_uri = Some(uri_drag.to_string());
                            if event.click_count >= 2 {
                                this.toggle_card_expansion(&uri_drag, cx);
                                return;
                            }
                            if event.modifiers.shift {
                                if !this.hub.selected_nodes.remove(uri_drag.as_ref()) {
                                    this.hub.selected_nodes.insert(uri_drag.to_string());
                                }
                                cx.notify();
                                return;
                            }
                            let mx: f32 = event.position.x.into();
                            let my: f32 = event.position.y.into();
                            let start_world = CanvasPoint {
                                x: (mx - this.viewport.x) / this.viewport.zoom,
                                y: (my - this.viewport.y) / this.viewport.zoom,
                            };

                            // If dragging a card that is part of a multi-selection, move ALL selected cards together!
                            let initial_positions: Vec<(String, CanvasPoint)> = if this
                                .hub
                                .selected_nodes
                                .contains(uri_drag.as_ref())
                                && this.hub.selected_nodes.len() > 1
                            {
                                let selected_uris: Vec<String> =
                                    this.hub.selected_nodes.iter().cloned().collect();
                                for u in &selected_uris {
                                    this.bring_node_to_front(u);
                                }
                                selected_uris
                                    .into_iter()
                                    .filter_map(|u| {
                                        this.nodes.get(&u).map(|n| (u, n.position))
                                    })
                                    .collect()
                            } else {
                                if !this.hub.selected_nodes.contains(uri_drag.as_ref()) {
                                    this.hub.selected_nodes.clear();
                                    this.hub.selected_nodes.insert(uri_drag.to_string());
                                }
                                this.nodes
                                    .get(uri_drag.as_ref())
                                    .map(|n| vec![(uri_drag.to_string(), n.position)])
                                    .unwrap_or_default()
                            };

                            if !initial_positions.is_empty() {
                                this.dragging_node = Some(CardDragState {
                                    start_world,
                                    initial_positions,
                                });
                            }
                            cx.notify();
                        }),
                    )
                    // Sleek organization color stripe cleanly flush inside card frame
                    .child(div().w(r(5.0)).flex_shrink_0().bg(stripe_color))
                    // Main header content (3 crisp rows, zero overflow)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_3()
                            .py_2p5()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            // Row 1: Checkbox + Bold Type Title + [Diff, Version, Reload]
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("sel-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .flex_shrink_0()
                                                    .size(r(16.0))
                                                    .rounded_sm()
                                                    .border_1()
                                                    .border_color(if is_selected {
                                                        theme.accent
                                                    } else {
                                                        theme.input_border
                                                    })
                                                    .bg(if is_selected {
                                                        theme.accent
                                                    } else {
                                                        theme.card_bg
                                                    })
                                                    .text_xs()
                                                    .text_color(rgb(0xffffff))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if !this
                                                            .hub
                                                            .selected_nodes
                                                            .remove(uri_select.as_ref())
                                                        {
                                                            this.hub
                                                                .selected_nodes
                                                                .insert(uri_select.to_string());
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .when(is_selected, |el| {
                                                        el.child(icon_rem(
                                                            Icon::Check,
                                                            11.0,
                                                            rgb(0xffffff),
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if node.error.is_some() {
                                                        theme.danger_text
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .truncate()
                                                    .child(if node.loading && node.response.is_none() {
                                                        "Loading…".to_string()
                                                    } else if node.error.is_some()
                                                        && node.response.is_none()
                                                    {
                                                        "Failed to load".to_string()
                                                    } else {
                                                        type_name.clone()
                                                    }),
                                            ),
                                    )
                                    // Right action cluster: neatly aligned inside header
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .when(diff_count > 0, |el| {
                                                el.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("diff-{}", node.uri).into(),
                                                        ))
                                                        .cursor_pointer()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(theme.warning_soft)
                                                        .text_color(theme.warning_text)
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.hub.selected_lo_uri =
                                                                    Some(uri_history_diff.to_string());
                                                                this.history_mode =
                                                                    HistoryViewMode::SelectedItem;
                                                                this.open_menu(
                                                                    MenuTab::History,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(format!("Δ{diff_count}")),
                                                )
                                            })
                                            .when_some(rev_label, |el, rv| {
                                                el.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("rev-pill-{}", node.uri).into(),
                                                        ))
                                                        .cursor_pointer()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(if is_older {
                                                            theme.warning_soft
                                                        } else {
                                                            theme.pill_bg
                                                        })
                                                        .border_1()
                                                        .border_color(if is_older {
                                                            theme.warning
                                                        } else {
                                                            theme.card_border
                                                        })
                                                        .hover(|s| s.bg(theme.card_border))
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(if is_older {
                                                            theme.warning_text
                                                        } else {
                                                            theme.text_secondary
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.hub.selected_lo_uri =
                                                                    Some(uri_history_rev.to_string());
                                                                this.history_mode =
                                                                    HistoryViewMode::SelectedItem;
                                                                this.open_menu(
                                                                    MenuTab::History,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(rv),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("reload-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .size(r(24.0))
                                                    .rounded_md()
                                                    .bg(theme.card_bg)
                                                    .border_1()
                                                    .border_color(theme.card_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .text_color(if node.loading {
                                                        theme.accent_text
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, _, cx| cx.stop_propagation(),
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.fetch_lo(uri_reload.to_string(), None, cx);
                                                    }))
                                                    .child(if node.loading {
                                                        div().child("…").into_any_element()
                                                    } else {
                                                        icon_rem(
                                                            Icon::Refresh,
                                                            13.0,
                                                            theme.text_secondary,
                                                        )
                                                        .into_any_element()
                                                    }),
                                            )
                                            .when(node.error.is_some(), |el| {
                                                el.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("rm-err-{}", node.uri).into(),
                                                        ))
                                                        .cursor_pointer()
                                                        .size(r(24.0))
                                                        .rounded_md()
                                                        .bg(theme.danger_soft)
                                                        .border_1()
                                                        .border_color(theme.danger)
                                                        .hover(|s| {
                                                            s.bg(theme.danger)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.remove_node(
                                                                    &uri_delete_err,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(icon_rem(
                                                            Icon::Close,
                                                            12.0,
                                                            theme.danger_text,
                                                        )),
                                                )
                                            }),
                                    ),
                            )
                            // Row 2: Org Name + Copyable Short ID chip
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .size(r(7.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(stripe_color),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_secondary)
                                                    .truncate()
                                                    .child(org_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("copy-{}", node.uri).into(),
                                            ))
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .max_w(r(160.0))
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(theme.pill_bg)
                                            .hover(|s| s.bg(theme.card_border))
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .truncate()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    uri_copy.to_string(),
                                                ));
                                                this.show_toast(
                                                    "Copied URI to clipboard",
                                                    false,
                                                    cx,
                                                );
                                            }))
                                            .child(node.short_id().to_string()),
                                    ),
                            )
                            // Row 3: Timestamp / Error + Inline Links Action + Expand Toggle
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(if node.error.is_some() {
                                                theme.danger_text
                                            } else {
                                                theme.text_muted
                                            })
                                            .truncate()
                                            .child(if let Some(ref err) = node.error {
                                                err.clone()
                                            } else if node.loading {
                                                "Refreshing…".to_string()
                                            } else {
                                                last_mod_short.unwrap_or_else(|| {
                                                    format!("{} fields", node.rows.len())
                                                })
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .when(link_count > 0 && !is_older, |el| {
                                                el.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("links-{}", node.uri).into(),
                                                        ))
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(theme.accent_soft)
                                                        .border_1()
                                                        .border_color(theme.accent_border)
                                                        .hover(|s| {
                                                            s.bg(theme.accent)
                                                                .text_color(rgb(0xffffff))
                                                        })
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(theme.accent_text)
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .whitespace_nowrap()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.spawn_linked_objects(
                                                                    &uri_links, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(if link_count == 1 {
                                                            "1 link".to_string()
                                                        } else {
                                                            format!("{link_count} links")
                                                        })
                                                        .child(icon_rem(
                                                            Icon::ArrowUpRight,
                                                            11.0,
                                                            theme.accent_text,
                                                        )),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("exp-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(theme.pill_bg)
                                                    .border_1()
                                                    .border_color(theme.card_border)
                                                    .hover(|s| s.bg(theme.card_border))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_secondary)
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .whitespace_nowrap()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, _, cx| cx.stop_propagation(),
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.toggle_card_expansion(&uri_expand, cx);
                                                    }))
                                                    .child(match expansion {
                                                        ExpansionState::Closed => "Details",
                                                        ExpansionState::Folded => "More",
                                                        ExpansionState::Expanded => "Hide",
                                                    })
                                                    .child(icon_rem(
                                                        match expansion {
                                                            ExpansionState::Expanded => {
                                                                Icon::ChevronUp
                                                            }
                                                            _ => Icon::ChevronDown,
                                                        },
                                                        12.0,
                                                        theme.text_secondary,
                                                    )),
                                            ),
                                    ),
                            ),
                    );
                if let Some(seq) = header_pulse_seq {
                    let pulse_id =
                        ElementId::Name(format!("search-hdr-pulse-{}-{seq}", node.uri).into());
                    header_el
                        .with_animation(
                            pulse_id,
                            gpui::Animation::new(std::time::Duration::from_millis(2000)),
                            move |el, t| {
                                let intensity = search_pulse_intensity(t);
                                el.bg(lerp_rgba(header_base_bg, pulse_tint, intensity))
                            },
                        )
                        .into_any_element()
                } else {
                    header_el.into_any_element()
                }
            })
            // Expanded Property List, Inline Add/Edit Composer & Action Footer
            .when(expansion != ExpansionState::Closed, |el| {
                let target_props_h = if expansion == ExpansionState::Folded {
                    210.0
                } else {
                    390.0
                };
                let from_h = node.prev_body_height;
                let to_h = target_props_h + if is_adding_here { 310.0 } else { 110.0 };
                let fade_in = from_h <= 1.0;
                let card_uri = node.uri.clone();
                let diff_map: HashMap<&str, &neoneplay_core::FieldDiff> =
                    if node.last_diffs.is_empty() {
                        HashMap::new()
                    } else {
                        node.last_diffs
                            .iter()
                            .map(|d| (d.row_id.as_str(), d))
                            .collect()
                    };
                let anim_id = ElementId::Name(
                    format!("card-exp-{}-{}", node.uri, node.expand_anim_seq).into(),
                );

                // Collect staged additions in deterministic display order
                let mut staged_adds: Vec<(&String, &neoneplay_core::StagedChange)> = node
                    .staged_changes
                    .iter()
                    .filter(|(_, ch)| ch.op == StagedOp::Add)
                    .collect();
                staged_adds.sort_by(|a, b| a.1.label.cmp(&b.1.label).then_with(|| a.0.cmp(b.0)));

                el.child(
                    div()
                        .w_full()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        // Full wrapped error callout when a fetch error exists
                        .when_some(node.error.clone(), |body, err| {
                            body.child(
                                div()
                                    .w_full()
                                    .px_2p5()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(theme.danger_soft)
                                    .text_xs()
                                    .text_color(theme.danger_text)
                                    .whitespace_normal()
                                    .child(selectable_text(
                                        format!("card-err-{}", node.uri),
                                        err,
                                    )),
                            )
                        })
                        // Scrollable property rows (stops scroll propagation so wheel never zooms canvas!)
                        .child(
                            div()
                                .id(ElementId::Name(format!("props-{}", node.uri).into()))
                                .w_full()
                                .max_h(r(target_props_h))
                                .overflow_y_scroll()
                                .on_scroll(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .flex()
                                .flex_col()
                                .gap_1()
                                .when(
                                    node.rows.is_empty() && staged_adds.is_empty() && node.error.is_none(),
                                    |list| {
                                        list.child(
                                            div()
                                                .w_full()
                                                .py_3()
                                                .px_2()
                                                .rounded_md()
                                                .bg(theme.pill_bg)
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .text_center()
                                                .child(if node.loading {
                                                    "Loading properties…"
                                                } else {
                                                    "No properties on this object yet."
                                                }),
                                        )
                                    },
                                )
                                .children(node.rows.iter().map(|row| {
                                    self.render_property_row(
                                        &card_uri,
                                        node,
                                        row,
                                        expansion,
                                        in_edit,
                                        diff_map.get(row.id.as_str()).copied(),
                                        cx,
                                    )
                                }))
                                // Staged new property rows (visible immediately with green +ADD badge & undo)
                                .children(staged_adds.into_iter().map(|(key, ch)| {
                                    let undo_uri = card_uri.clone();
                                    let undo_key = key.clone();
                                    let display_val =
                                        if ch.new_value.starts_with(neoneplay_ontology::CODE_LISTS_NS)
                                        {
                                            short_iri_name(&ch.new_value)
                                        } else {
                                            ch.new_value.clone()
                                        };
                                    div()
                                        .w_full()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.success_soft)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px_1()
                                                        .rounded_sm()
                                                        .bg(theme.success)
                                                        .text_color(rgb(0xffffff))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child("+ADD"),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .max_w(r(110.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(theme.success_text)
                                                        .truncate()
                                                        .child(selectable_text(
                                                            format!("st-lbl-{key}"),
                                                            format!("{}:", ch.label),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(theme.text_primary)
                                                        .truncate()
                                                        .child(selectable_text(
                                                            format!("st-val-{key}"),
                                                            display_val,
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!("undo-add-{key}").into(),
                                                ))
                                                .cursor_pointer()
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_md()
                                                .hover(|s| s.bg(theme.card_bg))
                                                .text_color(theme.success_text)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.undo_staged_change(
                                                        &undo_uri, &undo_key, cx,
                                                    );
                                                }))
                                                .child(icon_rem(
                                                    Icon::Close,
                                                    11.0,
                                                    theme.success_text,
                                                )),
                                        )
                                })),
                        )
                        // Inline "+ Add Property" button or Ontology-Aware Add Property Composer (in Edit mode)
                        .when(in_edit, |body| {
                            if is_adding_here {
                                body.child(self.render_add_property_composer(
                                    &node.uri,
                                    &type_name,
                                    cx,
                                ))
                            } else {
                                body.child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("add-prop-btn-{}", node.uri).into(),
                                        ))
                                        .cursor_pointer()
                                        .w_full()
                                        .py_1p5()
                                        .px_2p5()
                                        .rounded_lg()
                                        .bg(theme.pill_bg)
                                        .border_1()
                                        .border_color(theme.card_border)
                                        .hover(|s| {
                                            s.bg(theme.accent_soft)
                                                .border_color(theme.accent_border)
                                                .text_color(theme.accent_text)
                                        })
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_secondary)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_1()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_add_property(
                                                uri_add_toggle.to_string(),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child("+ Add Property"),
                                )
                            }
                        })
                        // Footer action toolbar
                        .child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme.card_border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .when(!in_edit && !is_older, |b| {
                                            b.child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("evt-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.card_bg)
                                                    .border_1()
                                                    .border_color(theme.card_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.load_events_for_lo(
                                                            uri_events.to_string(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Events"),
                                            )
                                        })
                                        .when(!is_older, |b| {
                                            let commit_ready = in_edit && staged_count > 0;
                                            b.child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("edit-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(if commit_ready {
                                                        theme.accent
                                                    } else if in_edit {
                                                        theme.pill_bg
                                                    } else {
                                                        theme.card_bg
                                                    })
                                                    .border_1()
                                                    .border_color(if commit_ready {
                                                        theme.accent
                                                    } else {
                                                        theme.card_border
                                                    })
                                                    .hover(move |s| {
                                                        if commit_ready {
                                                            s.bg(theme.accent_hover)
                                                        } else {
                                                            s.bg(theme.pill_bg)
                                                        }
                                                    })
                                                    .text_color(if commit_ready {
                                                        rgb(0xffffff)
                                                    } else if in_edit {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .whitespace_nowrap()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let commit = this
                                                            .nodes
                                                            .get(uri_edit.as_ref())
                                                            .map(|n| n.in_edit)
                                                            .unwrap_or(false);
                                                        if commit {
                                                            this.commit_staged_changes(
                                                                uri_edit.to_string(),
                                                                cx,
                                                            );
                                                        } else {
                                                            this.start_edit_node(
                                                                uri_edit.to_string(),
                                                                cx,
                                                            );
                                                        }
                                                    }))
                                                    .child(if in_edit {
                                                        if staged_count > 0 {
                                                            format!("Commit ({staged_count})")
                                                        } else {
                                                            "Done".to_string()
                                                        }
                                                    } else {
                                                        "Edit".to_string()
                                                    }),
                                            )
                                        })
                                        .when(in_edit, |b| {
                                            b.child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("rev-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.card_bg)
                                                    .border_1()
                                                    .border_color(theme.card_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.cancel_edit_node(&uri_revert, cx);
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
                                                    .id(ElementId::Name(
                                                        format!("hist-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.card_bg)
                                                    .border_1()
                                                    .border_color(theme.card_border)
                                                    .hover(|s| s.bg(theme.pill_bg))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.hub.selected_lo_uri =
                                                            Some(uri_history.to_string());
                                                        this.history_mode =
                                                            HistoryViewMode::SelectedItem;
                                                        this.open_menu(MenuTab::History, cx);
                                                    }))
                                                    .child("History"),
                                            )
                                            .child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("aud-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.accent_soft)
                                                    .border_1()
                                                    .border_color(theme.accent_border)
                                                    .hover(|s| {
                                                        s.bg(theme.accent)
                                                            .text_color(rgb(0xffffff))
                                                    })
                                                    .text_color(theme.accent_text)
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.history_mode =
                                                            HistoryViewMode::ServerAuditTrail;
                                                        this.open_menu(MenuTab::History, cx);
                                                        this.load_audit_trail(
                                                            uri_audit.to_string(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Audit"),
                                            )
                                        })
                                        .when(in_edit, |b| {
                                            // §2.8.1: De-emphasized destructive action on far right
                                            b.child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("rm-{}", node.uri).into(),
                                                    ))
                                                    .cursor_pointer()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(theme.danger_soft)
                                                    .hover(|s| {
                                                        s.bg(theme.danger)
                                                            .text_color(rgb(0xffffff))
                                                    })
                                                    .text_color(theme.danger_text)
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .whitespace_nowrap()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.remove_node(&uri_delete, cx);
                                                    }))
                                                    .child("Remove"),
                                            )
                                        }),
                                ),
                        )
                        .with_animation(anim_id, transition_200ms(), move |body, t| {
                            let op = if fade_in { t } else { 1.0 };
                            if t < 0.999 {
                                let cur_h = from_h + (to_h - from_h) * t;
                                body.max_h(r(cur_h)).overflow_hidden().opacity(op)
                            } else {
                                body.opacity(1.0)
                            }
                        }),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_property_row(
        &self,
        card_uri: &str,
        node: &LoNodeState,
        row: &neoneplay_core::PropertyRow,
        expansion: ExpansionState,
        in_edit: bool,
        row_diff: Option<&neoneplay_core::FieldDiff>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let indent_r = r((row.indentation as f32) * 12.0);
        let label_text = if row.array_index > 0 {
            format!("{} [{}]", row.label, row.array_index)
        } else {
            row.label.clone()
        };

        let pulse_seq = self
            .search_line_highlight
            .as_ref()
            .filter(|h| h.uri == card_uri && h.row_id.as_deref() == Some(row.id.as_str()))
            .map(|h| h.seq);
        let pulse_tint = gpui::Rgba {
            r: theme.accent.r,
            g: theme.accent.g,
            b: theme.accent.b,
            a: if theme.dark { 0.24 } else { 0.16 },
        };

        // Clean section sub-header for embedded objects (never shows raw `_:b1` blank node IDs!)
        if row.is_embedded_obj {
            let class_name = format_display_value(row);
            let sub_el = div()
                .w_full()
                .pl(indent_r)
                .px_1p5()
                .pt_1()
                .pb_0p5()
                .rounded_md()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .truncate()
                        .child(selectable_text(
                            format!("emb-lbl-{}", row.id),
                            label_text,
                        )),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded_md()
                        .bg(theme.pill_bg)
                        .text_color(theme.text_muted)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(selectable_text(
                            format!("emb-cls-{}", row.id),
                            class_name,
                        )),
                );
            return if let Some(seq) = pulse_seq {
                let pulse_id =
                    ElementId::Name(format!("search-row-pulse-{}-{seq}", row.id).into());
                let base_bg = rgba(0x00000000);
                sub_el
                    .with_animation(
                        pulse_id,
                        gpui::Animation::new(std::time::Duration::from_millis(2000)),
                        move |el, t| {
                            let intensity = search_pulse_intensity(t);
                            el.bg(lerp_rgba(base_bg, pulse_tint, intensity))
                        },
                    )
                    .into_any_element()
            } else {
                sub_el.into_any_element()
            };
        }

        let staged = node.staged_changes.get(&row.id);
        let is_staged_delete = staged.map(|s| s.op == StagedOp::Delete).unwrap_or(false);
        let is_staged_change = staged.map(|s| s.op == StagedOp::Change).unwrap_or(false);
        let editing_this_row = in_edit
            && self
                .card_editor
                .editing_row
                .as_ref()
                .map(|(u, r_id)| u == card_uri && r_id == &row.id)
                .unwrap_or(false);

        let row_bg = if is_staged_delete {
            theme.danger_soft
        } else if is_staged_change {
            theme.warning_soft
        } else {
            match row_diff.map(|d| d.kind) {
                Some(FieldDiffKind::Added) => theme.success_soft,
                Some(FieldDiffKind::Modified) => theme.warning_soft,
                Some(FieldDiffKind::Removed) => theme.danger_soft,
                None => rgba(0x00000000),
            }
        };

        let display_val = if let Some(ch) = staged.filter(|s| s.op == StagedOp::Change) {
            if ch.new_value.starts_with(neoneplay_ontology::CODE_LISTS_NS) {
                short_iri_name(&ch.new_value)
            } else {
                ch.new_value.clone()
            }
        } else {
            format_display_value(row)
        };

        let is_code_list = row.value.starts_with(neoneplay_ontology::CODE_LISTS_NS);
        let target_already_open = row.is_external_lo && self.nodes.contains_key(&row.value);

        let src_uri = card_uri.to_string();
        let row_clone_edit = row.clone();
        let row_clone_del = row.clone();
        let row_clone_save = row.clone();
        let undo_uri = card_uri.to_string();
        let undo_id = row.id.clone();
        let edit_uri = card_uri.to_string();
        let save_uri = card_uri.to_string();
        let del_uri = card_uri.to_string();
        let copy_val = row.value.clone();
        let row_id_copy = row.id.clone();
        let current_edit_val = staged
            .filter(|s| s.op == StagedOp::Change)
            .map(|s| s.new_value.clone())
            .unwrap_or_else(|| row.value.clone());

        let row_diff_hint = row_diff.map(|d| match d.kind {
            FieldDiffKind::Added => "+ new".to_string(),
            FieldDiffKind::Modified => format!("was {}", d.old_value.as_deref().unwrap_or("")),
            FieldDiffKind::Removed => "removed".to_string(),
        });

        let row_inner = div()
            .w_full()
            .px_1p5()
            .py_1()
            .rounded_md()
            .bg(row_bg)
            .when(row.indentation > 0, |el| {
                el.border_l_2().border_color(theme.card_border).pl_2()
            })
            .flex()
            .items_start()
            .justify_between()
            .gap_2()
            .text_xs()
                    // Property label column (selectable!)
                    .child(
                        div()
                            .w(r((118.0 - (row.indentation as f32 * 8.0)).clamp(76.0, 118.0)))
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if !row.is_valid || is_staged_delete {
                                theme.danger_text
                            } else {
                                theme.text_secondary
                            })
                            .truncate()
                            .child(selectable_text(
                                format!("lbl-{}", row.id),
                                format!("{label_text}:"),
                            )),
                    )
                    // Value / Inline Input / External Link column
                    .child(if editing_this_row {
                        let key_save_uri = save_uri.clone();
                        let key_save_row = row_clone_save.clone();
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_key_down(cx.listener(
                                move |this, event: &gpui::KeyDownEvent, _, cx| {
                                    match event.keystroke.key.as_str() {
                                        "enter" => {
                                            this.stage_edit_row(
                                                key_save_uri.clone(),
                                                &key_save_row,
                                                cx,
                                            );
                                        }
                                        "escape" => {
                                            this.card_editor.editing_row = None;
                                            cx.notify();
                                        }
                                        _ => {}
                                    }
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.card_editor.edit_row_value.clone()),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("save-row-{}", row.id).into()))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.stage_edit_row(save_uri.clone(), &row_clone_save, cx);
                                    }))
                                    .child(icon_rem(Icon::Check, 12.0, rgb(0xffffff))),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("cancel-row-{}", row.id).into()))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.pill_bg)
                                    .hover(|s| s.bg(theme.card_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.card_editor.editing_row = None;
                                        cx.notify();
                                    }))
                                    .child(icon_rem(Icon::Close, 12.0, theme.text_secondary)),
                            )
                            .into_any_element()
                    } else if row.is_external_lo && !is_staged_delete {
                        let target_uri = row.value.clone();
                        let edge_label = row.label.clone();
                        let predicate_iri = row.predicate_iri.clone();
                        let short_target = short_uri_tail(&row.value);
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id(ElementId::Name(format!("open-{}", row.id).into()))
                                    .cursor_pointer()
                                    .max_w_full()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(if target_already_open {
                                        theme.accent_soft
                                    } else {
                                        theme.pill_bg
                                    })
                                    .border_1()
                                    .border_color(if target_already_open {
                                        theme.accent_border
                                    } else {
                                        theme.card_border
                                    })
                                    .hover(|s| {
                                        s.bg(theme.accent_soft)
                                            .border_color(theme.accent_border)
                                            .text_color(theme.accent_text)
                                    })
                                    .text_color(if target_already_open {
                                        theme.accent_text
                                    } else {
                                        theme.text_primary
                                    })
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.spawn_single_link(
                                            &src_uri,
                                            target_uri.clone(),
                                            edge_label.clone(),
                                            Some(predicate_iri.clone()),
                                            cx,
                                        );
                                    }))
                                    .child(div().min_w_0().truncate().child(short_target))
                                    .child(icon_rem(
                                        Icon::ArrowUpRight,
                                        11.0,
                                        if target_already_open {
                                            theme.accent_text
                                        } else {
                                            theme.text_secondary
                                        },
                                    )),
                            )
                            .into_any_element()
                    } else if is_code_list && !is_staged_delete && !is_staged_change {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id(ElementId::Name(format!("val-{row_id_copy}").into()))
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.pill_bg)
                                    .border_1()
                                    .border_color(theme.card_border)
                                    .text_color(theme.text_primary)
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_val.clone(),
                                        ));
                                        this.show_toast("Copied code-list URI", false, cx);
                                    }))
                                    .child(display_val),
                            )
                            .into_any_element()
                    } else {
                        let rendered_val = if is_staged_delete {
                            format!("{display_val} (delete)")
                        } else if is_staged_change {
                            format!("{display_val} (was {})", row.value)
                        } else if let Some(hint) = row_diff_hint {
                            format!("{display_val} ({hint})")
                        } else {
                            display_val
                        };
                        let val_el = div()
                            .id(ElementId::Name(format!("val-{row_id_copy}").into()))
                            .flex_1()
                            .min_w_0()
                            .text_color(if is_staged_delete {
                                theme.danger_text
                            } else {
                                theme.text_primary
                            })
                            .when(expansion == ExpansionState::Folded, |el| el.truncate())
                            .when(expansion == ExpansionState::Expanded, |el| {
                                el.whitespace_normal()
                            })
                            .child(selectable_text(
                                format!("val-{row_id_copy}"),
                                rendered_val,
                            ));
                        val_el.into_any_element()
                    })
                    // Inline Edit / Delete / Undo buttons when in Edit mode
                    .when(in_edit && !editing_this_row, |r_el| {
                        if is_staged_delete || is_staged_change {
                            r_el.child(
                                div()
                                    .id(ElementId::Name(format!("undo-{}", row.id).into()))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.card_bg)
                                    .border_1()
                                    .border_color(theme.card_border)
                                    .hover(|s| s.bg(theme.pill_bg))
                                    .text_color(theme.text_secondary)
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.undo_staged_change(&undo_uri, &undo_id, cx);
                                    }))
                                    .child("Undo"),
                            )
                        } else {
                            let row_id_e = row_clone_edit.id.clone();
                            r_el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .flex_shrink_0()
                                    .when(row.is_editable, |acts| {
                                        acts.child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!("edit-row-{}", row.id).into(),
                                                ))
                                                .cursor_pointer()
                                                .px_1()
                                                .py_0p5()
                                                .rounded_sm()
                                                .hover(|s| s.bg(theme.pill_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.start_edit_row(
                                                            edit_uri.clone(),
                                                            row_id_e.clone(),
                                                            current_edit_val.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(icon_rem(
                                                    Icon::Pencil,
                                                    12.0,
                                                    theme.text_secondary,
                                                )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("del-{}", row.id).into(),
                                            ))
                                            .cursor_pointer()
                                            .px_1()
                                            .py_0p5()
                                            .rounded_sm()
                                            .hover(|s| {
                                                s.bg(theme.danger_soft)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.stage_delete_row(
                                                    &del_uri,
                                                    &row_clone_del,
                                                    cx,
                                                );
                                            }))
                                            .child(icon_rem(Icon::Close, 12.0, theme.text_muted)),
                                    ),
                            )
                        }
                    });

        let row_rendered: AnyElement = if let Some(seq) = pulse_seq {
            let pulse_id = ElementId::Name(format!("search-row-pulse-{}-{seq}", row.id).into());
            row_inner
                .with_animation(
                    pulse_id,
                    gpui::Animation::new(std::time::Duration::from_millis(2000)),
                    move |el, t| {
                        let intensity = search_pulse_intensity(t);
                        el.bg(lerp_rgba(row_bg, pulse_tint, intensity))
                    },
                )
                .into_any_element()
        } else {
            row_inner.into_any_element()
        };

        div()
            .w_full()
            .pl(indent_r)
            .child(row_rendered)
            .into_any_element()
    }

    /// Ontology-aware inline Add Property composer inside a card in Edit mode.
    fn render_add_property_composer(
        &self,
        card_uri: &str,
        class_name: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let query = self
            .card_editor
            .add_prop_query
            .read(cx)
            .text()
            .trim()
            .to_lowercase();

        // Pull valid properties for this class from the active composed ontology
        let mut class_props = self.ontology.properties_for_class(class_name);
        if class_props.is_empty() {
            class_props = self
                .ontology
                .properties
                .values()
                .filter(|p| !p.deprecated)
                .collect();
            class_props.sort_by(|a, b| a.local_name.cmp(&b.local_name));
        }

        let suggestions: Vec<(String, String, String, Option<String>)> = class_props
            .into_iter()
            .filter(|p| {
                query.is_empty()
                    || p.local_name.to_lowercase().contains(&query)
                    || p.label.to_lowercase().contains(&query)
            })
            .take(8)
            .map(|p| {
                let dtype = p
                    .ranges
                    .first()
                    .cloned()
                    .unwrap_or_else(|| format!("{XSD_NS}string"));
                let hint = p.ranges.first().map(|r| short_iri_name(r));
                (p.iri.clone(), p.local_name.clone(), dtype, hint)
            })
            .collect();

        // If the selected property's range matches a ONE Record CodeList, surface clickable code chips!
        let code_chips: Vec<(String, String)> = self
            .card_editor
            .selected_prop_range_hint
            .as_deref()
            .map(|hint| {
                self.ontology
                    .code_list_values(hint)
                    .iter()
                    .take(8)
                    .map(|cv| (cv.code.clone(), cv.iri.clone()))
                    .collect()
            })
            .unwrap_or_default();

        let uri_stage = card_uri.to_string();
        let uri_stage_key = card_uri.to_string();
        let selected_label = self.card_editor.selected_prop_label.clone();

        div()
            .w_full()
            .p_2p5()
            .rounded_lg()
            .bg(theme.pill_bg)
            .border_1()
            .border_color(theme.card_border)
            .flex()
            .flex_col()
            .gap_2()
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        this.stage_add_property(uri_stage_key.clone(), cx);
                    }
                    "escape" => {
                        this.card_editor.adding_on_card = None;
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Add Property"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("close-add-{card_uri}").into()))
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .hover(|s| s.bg(theme.card_border))
                            .text_xs()
                            .text_color(theme.text_muted)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.card_editor.adding_on_card = None;
                                cx.notify();
                            }))
                            .child("Close"),
                    ),
            )
            // Property filter / name input
            .child(self.card_editor.add_prop_query.clone())
            // Ontology property suggestion chips
            .when(!suggestions.is_empty(), |box_el| {
                box_el.child(
                    div()
                        .id(ElementId::Name(format!("prop-sugg-{card_uri}").into()))
                        .w_full()
                        .max_h(r(104.0))
                        .overflow_y_scroll()
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(suggestions.into_iter().map(|(iri, label, dtype, hint)| {
                            let is_picked = selected_label == label;
                            let chip_hint = hint.clone().unwrap_or_else(|| "string".into());
                            let label_display = label.clone();
                            div()
                                .id(ElementId::Name(format!("pick-{card_uri}-{label}").into()))
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .bg(if is_picked {
                                    theme.accent_soft
                                } else {
                                    theme.card_bg
                                })
                                .border_1()
                                .border_color(if is_picked {
                                    theme.accent_border
                                } else {
                                    theme.card_border
                                })
                                .hover(|s| {
                                    s.bg(theme.accent_soft)
                                        .border_color(theme.accent_border)
                                })
                                .text_xs()
                                .flex()
                                .items_center()
                                .gap_1()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_add_property(
                                        iri.clone(),
                                        label.clone(),
                                        dtype.clone(),
                                        hint.clone(),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(if is_picked {
                                            theme.accent_text
                                        } else {
                                            theme.text_primary
                                        })
                                        .child(label_display),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(format!("· {chip_hint}")),
                                )
                        })),
                )
            })
            // Value input
            .child(self.card_editor.add_prop_value.clone())
            // Optional CodeList quick-pick chips
            .when(!code_chips.is_empty(), |box_el| {
                box_el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(code_chips.into_iter().map(|(code, iri)| {
                            div()
                                .id(ElementId::Name(format!("code-{card_uri}-{code}").into()))
                                .cursor_pointer()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.card_border)
                                .hover(|s| {
                                    s.bg(theme.accent_soft)
                                        .border_color(theme.accent_border)
                                })
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.card_editor
                                        .add_prop_value
                                        .update(cx, |inp, cx| inp.set_value(iri.clone(), cx));
                                    cx.notify();
                                }))
                                .child(code)
                        })),
                )
            })
            // Stage Add button
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1p5()
                    .child(
                        div()
                            .id(ElementId::Name(format!("stage-add-{card_uri}").into()))
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.stage_add_property(uri_stage.clone(), cx);
                            }))
                            .child("Stage Add"),
                    ),
            )
    }
}
