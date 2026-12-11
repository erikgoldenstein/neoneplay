use neoneplay_core::{
    ActionRequestSummary, AuditTrail, CanvasDocument, CanvasEdge, CanvasNode, CanvasNodeData,
    CanvasPoint, CanvasViewport, ChangeHistoryEntry, FieldDiff, LoSnapshot, LogisticsEventRecord,
    LogisticsObjectResponse, PropertyLink, PropertyRow, StagedChange, StagedOp,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const CARD_WIDTH: f32 = 350.0;
pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 2.5;
pub const HEADER_HEIGHT: f32 = 74.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExpansionState {
    #[default]
    Closed = 0,
    Folded = 1,
    Expanded = 2,
}

impl ExpansionState {
    pub fn next(self) -> Self {
        match self {
            Self::Closed => Self::Folded,
            Self::Folded => Self::Expanded,
            Self::Expanded => Self::Closed,
        }
    }

    pub fn card_height(self) -> f32 {
        match self {
            Self::Closed => 104.0,
            Self::Folded => 310.0,
            Self::Expanded => 500.0,
        }
    }
}

/// Single unified menu tabs in an intuitive human workflow order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuTab {
    Servers,
    Create,
    Events,
    History,
    Workflows,
    Ontologies,
    Workspace,
}

impl MenuTab {
    pub const ALL: [Self; 7] = [
        Self::Servers,
        Self::Create,
        Self::Events,
        Self::History,
        Self::Workflows,
        Self::Ontologies,
        Self::Workspace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Servers => "Servers",
            Self::Create => "Create LO",
            Self::Events => "Events",
            Self::History => "History",
            Self::Workflows => "Workflows",
            Self::Ontologies => "Ontologies",
            Self::Workspace => "Workspace",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Servers => "Manage ONE Record server connections, OIDC/SAML SSO, and discovery",
            Self::Create => "Create a new Logistics Object using your active ontologies",
            Self::Events => "Inspect and post LogisticsEvents, StatusUpdateEvents, or Bulk Events",
            Self::History => "Track live changes, field diffs, snapshots, and server Audit Trails",
            Self::Workflows => "Action Requests, Subscriptions, Access Delegations & Verifications",
            Self::Ontologies => "Select ONE Record versions and load custom .ttl extension ontologies",
            Self::Workspace => "Save or restore canvas networks, proxy routing, and appearance",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryViewMode {
    #[default]
    AllOpenData,
    SelectedItem,
    ServerAuditTrail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowSubTab {
    #[default]
    ActionRequests,
    Subscriptions,
    AccessDelegations,
    Verifications,
}

#[derive(Debug, Clone)]
pub struct LoNodeState {
    pub uri: String,
    pub position: CanvasPoint,
    pub expansion: ExpansionState,
    pub loading: bool,
    pub error: Option<String>,
    pub response: Option<LogisticsObjectResponse>,
    pub rows: Vec<PropertyRow>,
    pub links: Vec<PropertyLink>,
    pub in_edit: bool,
    pub staged_changes: HashMap<String, StagedChange>,
    pub selected_revision_input: String,
    /// Latest live diffs detected on this card (highlighted directly on the card UI).
    pub last_diffs: Vec<FieldDiff>,
    /// Local revision snapshots captured while this card has been open.
    pub snapshots: Vec<LoSnapshot>,
    /// Previous expansion height & monotonic counter for smooth 200ms height transitions.
    pub prev_body_height: f32,
    pub expand_anim_seq: u64,
    /// Monotonic z-order so clicked/dragged cards always render on top.
    pub z_index: u64,
}

impl LoNodeState {
    pub fn new(uri: String, position: CanvasPoint) -> Self {
        Self {
            uri,
            position,
            expansion: ExpansionState::Closed,
            loading: true,
            error: None,
            response: None,
            rows: Vec::new(),
            links: Vec::new(),
            in_edit: false,
            staged_changes: HashMap::new(),
            selected_revision_input: String::new(),
            last_diffs: Vec::new(),
            snapshots: Vec::new(),
            prev_body_height: 0.0,
            expand_anim_seq: 0,
            z_index: 0,
        }
    }

    pub fn type_short_name(&self) -> String {
        self.response
            .as_ref()
            .and_then(|r| r.type_iri.as_deref())
            .map(short_iri_name)
            .unwrap_or_else(|| "...".to_string())
    }

    pub fn short_id(&self) -> String {
        short_uri_tail(&self.uri)
    }

    pub fn is_older_revision(&self) -> bool {
        let Some(r) = &self.response else {
            return false;
        };
        match (r.revision, r.latest_revision) {
            (Some(rev), Some(latest)) => rev < latest,
            _ => false,
        }
    }

    /// Best pre-layout estimate of the card's world-space height (at 1x zoom)
    /// before GPUI `prepaint` measures its exact height.
    pub fn estimated_card_height(&self) -> f32 {
        let header_h = 104.0;
        if self.expansion == ExpansionState::Closed {
            return header_h;
        }
        let max_props_h = if self.expansion == ExpansionState::Folded {
            210.0
        } else {
            390.0
        };
        let staged_adds = self
            .staged_changes
            .values()
            .filter(|c| c.op == StagedOp::Add)
            .count();
        let total_rows = self.rows.len() + staged_adds;
        let est_rows_h = if total_rows == 0 {
            34.0
        } else {
            (total_rows as f32 * 26.0).min(max_props_h)
        };
        let footer_h = 54.0;
        let edit_extra = if self.in_edit { 36.0 } else { 0.0 };
        header_h + 24.0 + est_rows_h + edit_extra + footer_h
    }
}

/// Extract the local name after `#` or `/` from an IRI.
pub fn short_iri_name(iri: &str) -> String {
    iri.rsplit_once('#')
        .or_else(|| iri.rsplit_once('/'))
        .map(|(_, s)| s)
        .unwrap_or(iri)
        .to_string()
}

/// Compact human-readable tail for a ONE Record URI (e.g. `logistics-objects/piece-001` -> `piece-001` or `last-two`).
pub fn short_uri_tail(uri: &str) -> String {
    let trimmed = uri.trim_end_matches('/');
    let parts: Vec<_> = trimmed.split('/').collect();
    if parts.len() >= 2 && parts[parts.len() - 2] == "logistics-objects" {
        parts[parts.len() - 1].to_string()
    } else if parts.len() >= 2 {
        parts[parts.len() - 2..].join("/")
    } else {
        trimmed.to_string()
    }
}

/// Format an RFC3339 or RFC2822 timestamp string into a concise, scannable label (e.g. `Dec 11, 15:30`).
pub fn format_timestamp_short(raw: &str) -> String {
    let s = raw.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return dt.format("%b %d, %H:%M").to_string();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(s) {
        return dt.format("%b %d, %H:%M").to_string();
    }
    s.to_string()
}

/// Format a `PropertyRow`'s display value cleanly for human readers:
/// - Code-list URIs (`.../code-lists/MeasurementUnitCode#KGM`) -> `KGM`
/// - Embedded objects -> short class name (`Value`, `Dimensions`, etc.) instead of `_:b1`
/// - Regular values -> untouched value text
pub fn format_display_value(row: &PropertyRow) -> String {
    if row.is_embedded_obj {
        let cls = short_iri_name(&row.datatype_iri);
        if cls.is_empty() || cls.starts_with('_') {
            "Object".to_string()
        } else {
            cls
        }
    } else if row.value.starts_with(neoneplay_ontology::CODE_LISTS_NS) {
        short_iri_name(&row.value)
    } else {
        row.value.clone()
    }
}

/// Zoom `viewport` multiplicatively by `factor` while keeping the world point under
/// screen position `(anchor_x, anchor_y)` stationary.
pub fn zoom_viewport_at(
    viewport: &mut CanvasViewport,
    anchor_x: f32,
    anchor_y: f32,
    factor: f32,
) -> bool {
    let old_zoom = viewport.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    let new_zoom = (old_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    if (new_zoom - old_zoom).abs() < 1e-5 {
        return false;
    }
    let ratio = new_zoom / old_zoom;
    viewport.x = anchor_x - (anchor_x - viewport.x) * ratio;
    viewport.y = anchor_y - (anchor_y - viewport.y) * ratio;
    viewport.zoom = new_zoom;
    true
}

/// Compute a `CanvasViewport` that frames all cards cleanly inside `(vw, vh)` below the top header.
pub fn fit_viewport_to_nodes(
    nodes: &HashMap<String, LoNodeState>,
    measured_heights: &HashMap<String, f32>,
    vw: f32,
    vh: f32,
) -> CanvasViewport {
    if nodes.is_empty() || vw <= 100.0 || vh <= 100.0 {
        return CanvasViewport::default();
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (uri, node) in nodes {
        let h = measured_heights
            .get(uri)
            .copied()
            .unwrap_or_else(|| node.estimated_card_height());
        min_x = min_x.min(node.position.x);
        min_y = min_y.min(node.position.y);
        max_x = max_x.max(node.position.x + CARD_WIDTH);
        max_y = max_y.max(node.position.y + h);
    }

    let content_w = (max_x - min_x).max(CARD_WIDTH);
    let content_h = (max_y - min_y).max(120.0);

    let pad_x = 80.0;
    let pad_top = HEADER_HEIGHT + 44.0;
    let pad_bottom = 64.0;
    let avail_w = (vw - pad_x * 2.0).max(120.0);
    let avail_h = (vh - pad_top - pad_bottom).max(120.0);

    let zoom = (avail_w / content_w)
        .min(avail_h / content_h)
        .clamp(MIN_ZOOM, 1.15);

    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let target_cx = vw * 0.5;
    let target_cy = pad_top + avail_h * 0.5;

    CanvasViewport {
        x: target_cx - cx * zoom,
        y: target_cy - cy * zoom,
        zoom,
    }
}

/// Returns true if a screen-space rectangle `(x, y, w, h)` intersects the visible viewport
/// `(0..viewport_w, 0..viewport_h)` expanded by `margin` pixels.
pub fn is_rect_in_viewport(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    viewport_w: f32,
    viewport_h: f32,
    margin: f32,
) -> bool {
    x + w >= -margin
        && x <= viewport_w + margin
        && y + h >= -margin
        && y <= viewport_h + margin
}

/// Which boundary side of a card a floating edge attaches to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSide {
    Top,
    Right,
    Bottom,
    Left,
}

impl EdgeSide {
    /// Outward unit normal vector pointing away from the card.
    pub fn normal(self) -> (f32, f32) {
        match self {
            Self::Top => (0.0, -1.0),
            Self::Right => (1.0, 0.0),
            Self::Bottom => (0.0, 1.0),
            Self::Left => (-1.0, 0.0),
        }
    }

    /// Unit tangent vector along the card's edge (used for parallel edge spacing).
    pub fn tangent(self) -> (f32, f32) {
        match self {
            Self::Top | Self::Bottom => (1.0, 0.0),
            Self::Left | Self::Right => (0.0, 1.0),
        }
    }
}

/// World-space floating intersection points & sides on source and target cards.
#[derive(Debug, Clone, Copy)]
pub struct FloatingEdgeAnchors {
    pub sx: f32,
    pub sy: f32,
    pub source_side: EdgeSide,
    pub tx: f32,
    pub ty: f32,
    pub target_side: EdgeSide,
}

pub fn compute_floating_edge_anchors(
    src_pos: CanvasPoint,
    src_w: f32,
    src_h: f32,
    dst_pos: CanvasPoint,
    dst_w: f32,
    dst_h: f32,
) -> FloatingEdgeAnchors {
    let (sx, sy, source_side) = rect_intersection(src_pos, src_w, src_h, dst_pos, dst_w, dst_h);
    let (tx, ty, target_side) = rect_intersection(dst_pos, dst_w, dst_h, src_pos, src_w, src_h);
    FloatingEdgeAnchors {
        sx,
        sy,
        source_side,
        tx,
        ty,
        target_side,
    }
}

/// Exact ray-box intersection from `from`'s center toward `to`'s center, inset slightly
/// away from rounded corners so edges always attach cleanly to a flat card side.
fn rect_intersection(
    from: CanvasPoint,
    fw: f32,
    fh: f32,
    to: CanvasPoint,
    tw: f32,
    th: f32,
) -> (f32, f32, EdgeSide) {
    let hw = (fw * 0.5).max(1.0);
    let hh = (fh * 0.5).max(1.0);
    let cx = from.x + hw;
    let cy = from.y + hh;
    let dx = (to.x + tw * 0.5) - cx;
    let dy = (to.y + th * 0.5) - cy;

    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return (cx + hw, cy, EdgeSide::Right);
    }

    let corner_inset_x = (hw - 16.0).max(0.0);
    let corner_inset_y = (hh - 16.0).max(0.0);

    if dx.abs() * hh >= dy.abs() * hw {
        // Exits Left or Right side
        let side = if dx >= 0.0 {
            EdgeSide::Right
        } else {
            EdgeSide::Left
        };
        let x = if dx >= 0.0 { cx + hw } else { cx - hw };
        let y_off = (dy * (hw / dx.abs())).clamp(-corner_inset_y, corner_inset_y);
        (x, cy + y_off, side)
    } else {
        // Exits Top or Bottom side
        let side = if dy >= 0.0 {
            EdgeSide::Bottom
        } else {
            EdgeSide::Top
        };
        let y = if dy >= 0.0 { cy + hh } else { cy - hh };
        let x_off = (dx * (hh / dy.abs())).clamp(-corner_inset_x, corner_inset_x);
        (cx + x_off, y, side)
    }
}

/// Screen-space cubic Bézier curve, filled dart arrowhead, and midpoint label geometry.
#[derive(Debug, Clone, Copy)]
pub struct EdgeGeometry {
    pub p0: (f32, f32),
    pub ctrl1: (f32, f32),
    pub ctrl2: (f32, f32),
    pub line_end: (f32, f32),
    pub tip: (f32, f32),
    pub arrow_left: (f32, f32),
    pub arrow_right: (f32, f32),
    pub arrow_notch: (f32, f32),
    pub label_pos: (f32, f32),
    pub stroke_width: f32,
    pub dot_radius: f32,
}

/// Compute screen-space Bézier curve + exact tangent-aligned dart arrowhead + midpoint label.
/// `parallel_slot` separates parallel or bidirectional edges between the same pair of cards.
pub fn compute_edge_geometry(
    anchors: FloatingEdgeAnchors,
    viewport: CanvasViewport,
    parallel_slot: f32,
) -> EdgeGeometry {
    let zoom = viewport.zoom;
    let (snx, sny) = anchors.source_side.normal();
    let (tnx, tny) = anchors.target_side.normal();
    let (stx, sty) = anchors.source_side.tangent();
    let (ttx, tty) = anchors.target_side.tangent();

    let slot_offset = parallel_slot * 18.0 * zoom;
    let start_nudge = 1.5 * zoom;
    let tip_gap = 3.5 * zoom;

    let p0 = (
        anchors.sx * zoom + viewport.x + snx * start_nudge + stx * slot_offset,
        anchors.sy * zoom + viewport.y + sny * start_nudge + sty * slot_offset,
    );
    let tip = (
        anchors.tx * zoom + viewport.x + tnx * tip_gap + ttx * slot_offset,
        anchors.ty * zoom + viewport.y + tny * tip_gap + tty * slot_offset,
    );

    let dx = tip.0 - p0.0;
    let dy = tip.1 - p0.1;
    let dist = (dx * dx + dy * dy).sqrt();

    let handle = if dist < 1.0 {
        24.0 * zoom
    } else {
        (dist * 0.42).clamp((24.0 * zoom).min(dist * 0.5), 140.0 * zoom)
    };

    // Slight perpendicular curve bow for parallel/bidirectional edges so curves & labels never collide
    let (perp_x, perp_y) = if dist > 1e-3 {
        (-dy / dist, dx / dist)
    } else {
        (0.0, 0.0)
    };
    let bow = parallel_slot * 26.0 * zoom;

    let ctrl1 = (
        p0.0 + snx * handle + perp_x * bow,
        p0.1 + sny * handle + perp_y * bow,
    );
    let ctrl2 = (
        tip.0 + tnx * handle + perp_x * bow,
        tip.1 + tny * handle + perp_y * bow,
    );

    // Arrival tangent at t=1 is (tip - ctrl2); fall back to (tip - p0) if degenerate
    let mut vx = tip.0 - ctrl2.0;
    let mut vy = tip.1 - ctrl2.1;
    let mut vlen = (vx * vx + vy * vy).sqrt();
    if vlen < 1e-3 {
        vx = dx;
        vy = dy;
        vlen = dist.max(1e-3);
    }
    let ux = vx / vlen;
    let uy = vy / vlen;

    let head_len = (10.5 * zoom).clamp(5.0, 18.0);
    let head_half_w = (4.8 * zoom).clamp(2.4, 8.5);
    let notch_dist = head_len * 0.74;

    let arrow_notch = (tip.0 - ux * notch_dist, tip.1 - uy * notch_dist);
    let arrow_left = (
        tip.0 - ux * head_len - uy * head_half_w,
        tip.1 - uy * head_len + ux * head_half_w,
    );
    let arrow_right = (
        tip.0 - ux * head_len + uy * head_half_w,
        tip.1 - uy * head_len - ux * head_half_w,
    );

    // Terminate stroke at the dart notch so it never pokes through the sharp tip
    let line_end = arrow_notch;

    // Exact cubic Bézier midpoint at t = 0.5: 0.125*P0 + 0.375*P1 + 0.375*P2 + 0.125*P3
    let label_pos = (
        0.125 * p0.0 + 0.375 * ctrl1.0 + 0.375 * ctrl2.0 + 0.125 * line_end.0,
        0.125 * p0.1 + 0.375 * ctrl1.1 + 0.375 * ctrl2.1 + 0.125 * line_end.1,
    );

    EdgeGeometry {
        p0,
        ctrl1,
        ctrl2,
        line_end,
        tip,
        arrow_left,
        arrow_right,
        arrow_notch,
        label_pos,
        stroke_width: (2.0 * zoom).clamp(1.1, 3.5),
        dot_radius: (3.2 * zoom).clamp(1.6, 5.5),
    }
}

/// Export current nodes/edges/viewport to a `CanvasDocument` (compatible with legacy `nf-*.json`).
pub fn export_canvas_document(
    nodes: &HashMap<String, LoNodeState>,
    edges: &[CanvasEdge],
    viewport: CanvasViewport,
) -> CanvasDocument {
    CanvasDocument {
        nodes: nodes
            .values()
            .map(|n| CanvasNode {
                id: n.uri.clone(),
                r#type: "LO".to_string(),
                data: CanvasNodeData { uri: n.uri.clone() },
                position: n.position,
            })
            .collect(),
        edges: edges.to_vec(),
        viewport,
    }
}

/// Toast notification banner displayed briefly at bottom-center.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToastMessage {
    pub id: Uuid,
    pub text: String,
    pub is_error: bool,
}

/// Cached per-session ONE Record 2.3.0 operational state for modals.
#[derive(Debug, Clone, Default)]
pub struct HubState {
    pub selected_lo_uri: Option<String>,
    pub selected_nodes: HashSet<String>,
    pub events: Vec<LogisticsEventRecord>,
    pub events_loading: bool,
    pub audit_trail: Option<AuditTrail>,
    pub audit_loading: bool,
    pub action_requests: Vec<ActionRequestSummary>,
    pub subscriptions_json: Option<String>,
    pub last_delegation_uri: Option<String>,
    pub last_verification_uri: Option<String>,
    /// Chronological live change history across all open Logistics Objects.
    pub history_feed: Vec<ChangeHistoryEntry>,
    /// When enabled, periodically polls open cards to visualize live incoming changes.
    pub live_watch_enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_viewport_at_keeps_world_point_under_cursor_stationary() {
        let mut vp = CanvasViewport {
            x: 120.0,
            y: -45.0,
            zoom: 1.0,
        };
        let cursor_x = 640.0;
        let cursor_y = 380.0;
        let world_x_before = (cursor_x - vp.x) / vp.zoom;
        let world_y_before = (cursor_y - vp.y) / vp.zoom;

        assert!(zoom_viewport_at(&mut vp, cursor_x, cursor_y, 1.35));
        let world_x_after = (cursor_x - vp.x) / vp.zoom;
        let world_y_after = (cursor_y - vp.y) / vp.zoom;

        assert!((world_x_after - world_x_before).abs() < 1e-3);
        assert!((world_y_after - world_y_before).abs() < 1e-3);

        // Zoom back out around another cursor point
        let cursor2_x = 220.0;
        let cursor2_y = 510.0;
        let wx2_before = (cursor2_x - vp.x) / vp.zoom;
        let wy2_before = (cursor2_y - vp.y) / vp.zoom;

        assert!(zoom_viewport_at(&mut vp, cursor2_x, cursor2_y, 0.5));
        let wx2_after = (cursor2_x - vp.x) / vp.zoom;
        let wy2_after = (cursor2_y - vp.y) / vp.zoom;

        assert!((wx2_after - wx2_before).abs() < 1e-3);
        assert!((wy2_after - wy2_before).abs() < 1e-3);
    }

    #[test]
    fn floating_edge_anchors_hit_card_boundaries_with_sides() {
        // Horizontal: Right -> Left
        let h = compute_floating_edge_anchors(
            CanvasPoint { x: 0.0, y: 0.0 },
            350.0,
            112.0,
            CanvasPoint { x: 700.0, y: 0.0 },
            350.0,
            112.0,
        );
        assert_eq!(h.source_side, EdgeSide::Right);
        assert_eq!(h.target_side, EdgeSide::Left);
        assert!((h.sx - 350.0).abs() < 0.5);
        assert!((h.sy - 56.0).abs() < 0.5);
        assert!((h.tx - 700.0).abs() < 0.5);
        assert!((h.ty - 56.0).abs() < 0.5);

        // Vertical: Bottom -> Top
        let v = compute_floating_edge_anchors(
            CanvasPoint { x: 100.0, y: 0.0 },
            350.0,
            112.0,
            CanvasPoint { x: 100.0, y: 400.0 },
            350.0,
            112.0,
        );
        assert_eq!(v.source_side, EdgeSide::Bottom);
        assert_eq!(v.target_side, EdgeSide::Top);
        assert!((v.sx - 275.0).abs() < 0.5);
        assert!((v.sy - 112.0).abs() < 0.5);
        assert!((v.tx - 275.0).abs() < 0.5);
        assert!((v.ty - 400.0).abs() < 0.5);

        // Arrowhead for vertical edge points straight down into top edge
        let geom = compute_edge_geometry(v, CanvasViewport::default(), 0.0);
        assert!(geom.tip.1 > geom.arrow_notch.1);
        assert!((geom.tip.0 - geom.arrow_notch.0).abs() < 0.5);
    }

    #[test]
    fn viewport_culling_rejects_offscreen_rects() {
        assert!(is_rect_in_viewport(
            100.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0
        ));
        assert!(is_rect_in_viewport(
            -300.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0
        ));
        assert!(!is_rect_in_viewport(
            -500.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0
        ));
        assert!(!is_rect_in_viewport(
            1600.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0
        ));
        assert!(!is_rect_in_viewport(
            100.0, 1100.0, 350.0, 112.0, 1400.0, 900.0, 80.0
        ));
    }

    #[test]
    fn formats_timestamps_and_code_list_values_cleanly() {
        assert_eq!(
            format_timestamp_short("2026-12-11T15:30:12.482Z"),
            "Dec 11, 15:30"
        );
        assert_eq!(
            short_uri_tail("http://127.0.0.1:8090/logistics-objects/piece-001"),
            "piece-001"
        );
        let row = PropertyRow {
            id: "r1".into(),
            parent_iri: "http://example/lo/1".into(),
            predicate_iri: "https://onerecord.iata.org/ns/cargo#unit".into(),
            label: "unit".into(),
            description: String::new(),
            value: "https://onerecord.iata.org/ns/code-lists/MeasurementUnitCode#KGM".into(),
            datatype_iri: "https://onerecord.iata.org/ns/code-lists/MeasurementUnitCode".into(),
            indentation: 1,
            array_index: 0,
            is_editable: true,
            is_external_lo: false,
            is_embedded_obj: false,
            is_url: true,
            is_valid: true,
            is_added: false,
        };
        assert_eq!(format_display_value(&row), "KGM");
    }
}
