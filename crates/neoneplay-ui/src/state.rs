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
    UiSettings,
}

impl MenuTab {
    pub const ALL: [Self; 8] = [
        Self::Servers,
        Self::Create,
        Self::Events,
        Self::History,
        Self::Workflows,
        Self::Ontologies,
        Self::Workspace,
        Self::UiSettings,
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
            Self::UiSettings => "UI Settings",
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
            Self::Workspace => "Save or restore canvas networks and configure proxy routing",
            Self::UiSettings => "Customize appearance, notification auto-dismiss timing, and UI preferences",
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
    /// Pre-formatted display strings cached on load so pan/drag/zoom frames avoid per-frame parsing.
    pub short_id_cached: String,
    pub type_short_cached: String,
    pub last_mod_short_cached: Option<String>,
    pub host_fallback_cached: String,
    /// Lowercased raw JSON-LD body text cached on load for fast full-text search fallback.
    pub raw_body_lower_cached: String,
}

impl LoNodeState {
    pub fn new(uri: String, position: CanvasPoint) -> Self {
        let short_id_cached = short_uri_tail(&uri);
        let host_fallback_cached = url::Url::parse(&uri)
            .ok()
            .and_then(|u| u.host_str().map(ToString::to_string))
            .unwrap_or_else(|| "Unknown Server".into());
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
            short_id_cached,
            type_short_cached: "...".to_string(),
            last_mod_short_cached: None,
            host_fallback_cached,
            raw_body_lower_cached: String::new(),
        }
    }

    /// Recompute cached display strings after `response` changes (avoids per-frame RFC3339/IRI parsing).
    pub fn refresh_cached_display(&mut self) {
        self.type_short_cached = self
            .response
            .as_ref()
            .and_then(|r| r.type_iri.as_deref())
            .map(short_iri_name)
            .unwrap_or_else(|| "...".to_string());
        self.last_mod_short_cached = self
            .response
            .as_ref()
            .and_then(|r| r.last_modified.as_deref())
            .map(format_timestamp_short);
        self.raw_body_lower_cached = self
            .response
            .as_ref()
            .and_then(|r| serde_json::to_string(&r.body).ok())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
    }

    pub fn type_short_name(&self) -> &str {
        &self.type_short_cached
    }

    pub fn short_id(&self) -> &str {
        &self.short_id_cached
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
    pub fn estimated_card_height(&self, is_adding_property: bool) -> f32 {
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
            38.0
        } else {
            (total_rows as f32 * 28.0).min(max_props_h)
        };
        let error_extra = if self.error.is_some() { 64.0 } else { 0.0 };
        let edit_extra = if self.in_edit {
            if is_adding_property { 290.0 } else { 40.0 }
        } else {
            0.0
        };
        let footer_h = 56.0;
        header_h + 24.0 + error_extra + est_rows_h + edit_extra + footer_h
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

/// Compact human-readable tail for a ONE Record URI (e.g. `logistics-objects/piece-001` -> `piece-001`).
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

/// Quantize `16.0 * zoom` to 0.5px buckets so continuous wheel/pinch zoom reuses
/// glyph shaping & texture atlas entries instead of thrashing on every fractional float.
#[inline]
pub fn quantize_rem_size_px(zoom: f32) -> f32 {
    let raw = (16.0 * zoom).clamp(4.0, 48.0);
    (raw * 2.0).round() * 0.5
}

/// Ensure a viewport has finite coordinates and a safe, clamped zoom in `MIN_ZOOM..=MAX_ZOOM`.
/// Invalid (`<= 0.0` or non-finite) zoom values default cleanly to `1.0`.
pub fn sanitize_viewport(vp: CanvasViewport) -> CanvasViewport {
    let x = if vp.x.is_finite() { vp.x } else { 0.0 };
    let y = if vp.y.is_finite() { vp.y } else { 0.0 };
    let zoom = if vp.zoom.is_finite() && vp.zoom > 0.0 {
        vp.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    };
    CanvasViewport { x, y, zoom }
}

/// Zoom `viewport` multiplicatively by `factor` while keeping the world point under
/// screen position `(anchor_x, anchor_y)` stationary. Repairs invalid stored viewports.
pub fn zoom_viewport_at(
    viewport: &mut CanvasViewport,
    anchor_x: f32,
    anchor_y: f32,
    factor: f32,
) -> bool {
    let sanitized = sanitize_viewport(*viewport);
    let repaired = (sanitized.x != viewport.x)
        || (sanitized.y != viewport.y)
        || (sanitized.zoom != viewport.zoom)
        || !viewport.x.is_finite()
        || !viewport.y.is_finite()
        || !viewport.zoom.is_finite();
    *viewport = sanitized;

    if !anchor_x.is_finite() || !anchor_y.is_finite() || !factor.is_finite() || factor <= 0.0 {
        return repaired;
    }

    let old_zoom = viewport.zoom;
    let new_zoom = (old_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    if (new_zoom - old_zoom).abs() < 1e-5 {
        return repaired;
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
    adding_on_card: Option<&str>,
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
        let is_adding = adding_on_card == Some(uri.as_str());
        let h = measured_heights
            .get(uri)
            .copied()
            .unwrap_or_else(|| node.estimated_card_height(is_adding));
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

    sanitize_viewport(CanvasViewport {
        x: target_cx - cx * zoom,
        y: target_cy - cy * zoom,
        zoom,
    })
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

/// World-space floating intersection points, sides, and card geometry for an edge.
#[derive(Debug, Clone, Copy)]
pub struct FloatingEdgeAnchors {
    pub sx: f32,
    pub sy: f32,
    pub source_side: EdgeSide,
    pub src_pos: CanvasPoint,
    pub src_w: f32,
    pub src_h: f32,
    pub tx: f32,
    pub ty: f32,
    pub target_side: EdgeSide,
    pub dst_pos: CanvasPoint,
    pub dst_w: f32,
    pub dst_h: f32,
    pub is_self_loop: bool,
    pub cards_overlap: bool,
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
    let cards_overlap = src_pos.x < dst_pos.x + dst_w
        && src_pos.x + src_w > dst_pos.x
        && src_pos.y < dst_pos.y + dst_h
        && src_pos.y + src_h > dst_pos.y;
    FloatingEdgeAnchors {
        sx,
        sy,
        source_side,
        src_pos,
        src_w,
        src_h,
        tx,
        ty,
        target_side,
        dst_pos,
        dst_w,
        dst_h,
        is_self_loop: false,
        cards_overlap,
    }
}

/// Compute dedicated anchors for a self-referencing Logistics Object edge (`source == target`).
pub fn compute_self_loop_anchors(
    pos: CanvasPoint,
    w: f32,
    h: f32,
) -> FloatingEdgeAnchors {
    let corner_inset = 18.0_f32.min(h * 0.25);
    let usable = (h * 0.5 - corner_inset).max(4.0);
    let cy = pos.y + h * 0.5;
    let dy = (usable * 0.6).max(10.0).min(usable);
    FloatingEdgeAnchors {
        sx: pos.x + w,
        sy: cy - dy,
        source_side: EdgeSide::Right,
        src_pos: pos,
        src_w: w,
        src_h: h,
        tx: pos.x + w,
        ty: cy + dy,
        target_side: EdgeSide::Right,
        dst_pos: pos,
        dst_w: w,
        dst_h: h,
        is_self_loop: true,
        cards_overlap: true,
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
        let side = if dx >= 0.0 {
            EdgeSide::Right
        } else {
            EdgeSide::Left
        };
        let x = if dx >= 0.0 { cx + hw } else { cx - hw };
        let y_off = (dy * (hw / dx.abs())).clamp(-corner_inset_y, corner_inset_y);
        (x, cy + y_off, side)
    } else {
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

/// Clamp a parallel port coordinate strictly inside the straight portion of a card's side,
/// preventing parallel offsets from ever pushing an edge anchor outside rounded corners.
/// Returns `(clamped_x, clamped_y, actual_lane_spacing)`.
fn clamp_port_to_side(
    base_x: f32,
    base_y: f32,
    side: EdgeSide,
    card_pos: CanvasPoint,
    card_w: f32,
    card_h: f32,
    parallel_slot: f32,
    parallel_total: usize,
) -> (f32, f32, f32) {
    const CORNER_MARGIN: f32 = 16.0;
    let (usable_span, desired_spacing) = match side {
        EdgeSide::Top | EdgeSide::Bottom => ((card_w - CORNER_MARGIN * 2.0).max(0.0), 56.0_f32),
        EdgeSide::Left | EdgeSide::Right => ((card_h - CORNER_MARGIN * 2.0).max(0.0), 34.0_f32),
    };
    let spacing = if parallel_total > 1 && usable_span > 1.0 {
        let max_fit = usable_span / (parallel_total as f32 - 1.0);
        desired_spacing.min(max_fit)
    } else {
        0.0
    };
    let (tx, ty) = side.tangent();
    let x = base_x + tx * (parallel_slot * spacing);
    let y = base_y + ty * (parallel_slot * spacing);

    match side {
        EdgeSide::Top | EdgeSide::Bottom => {
            let min_x = card_pos.x + CORNER_MARGIN.min(card_w * 0.5);
            let max_x = card_pos.x + card_w - CORNER_MARGIN.min(card_w * 0.5);
            (x.clamp(min_x, max_x), base_y, spacing)
        }
        EdgeSide::Left | EdgeSide::Right => {
            let min_y = card_pos.y + CORNER_MARGIN.min(card_h * 0.5);
            let max_y = card_pos.y + card_h - CORNER_MARGIN.min(card_h * 0.5);
            (base_x, y.clamp(min_y, max_y), spacing)
        }
    }
}

/// Screen-space cubic Bézier curve, filled dart arrowhead, midpoint label, and exact cull bounds.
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
    /// Conservative screen-space `(min_x, min_y, max_x, max_y)` including stroke, dart, and dot.
    pub cull_bounds: (f32, f32, f32, f32),
}

fn build_cull_bounds(
    pts: &[(f32, f32)],
    pad: f32,
) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(x, y) in pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    (min_x - pad, min_y - pad, max_x + pad, max_y + pad)
}

/// Compute screen-space Bézier curve + exact tangent-aligned dart arrowhead + midpoint label.
/// Guarantees:
/// - Parallel ports are strictly clamped within each card's straight side span.
/// - Self-links render as clean external loops.
/// - Short-clearance & overlapping edges never fold back into the source card or reverse their
///   shaft relative to their arrowhead (`(line_end - ctrl2) · arrow_dir > 0` always).
pub fn compute_edge_geometry(
    anchors: FloatingEdgeAnchors,
    viewport: CanvasViewport,
    parallel_slot: f32,
    parallel_total: usize,
) -> EdgeGeometry {
    let vp = sanitize_viewport(viewport);
    let zoom = vp.zoom;
    let stroke_width = (2.0 * zoom).clamp(1.1, 3.5);
    let dot_radius = (3.2 * zoom).clamp(1.6, 5.5);

    // Self-loop: crisp external loop departing upper-right and arriving lower-right
    if anchors.is_self_loop {
        let loop_index = parallel_slot.abs();
        let loop_reach = (56.0 + loop_index * 24.0) * zoom;
        let tip_gap = 3.0 * zoom;
        let head_len = (10.0 * zoom).clamp(5.0, 18.0);
        let head_half_w = head_len * 0.46;
        let notch_dist = head_len * 0.74;

        let p0 = (
            anchors.sx * zoom + vp.x + 1.5 * zoom,
            anchors.sy * zoom + vp.y,
        );
        let tip = (
            anchors.tx * zoom + vp.x + tip_gap,
            anchors.ty * zoom + vp.y,
        );
        // Arrival direction points straight LEFT (-1, 0) into the right edge
        let ux = -1.0_f32;
        let uy = 0.0_f32;
        let arrow_notch = (tip.0 - ux * notch_dist, tip.1 - uy * notch_dist);
        let arrow_left = (
            tip.0 - ux * head_len - uy * head_half_w,
            tip.1 - uy * head_len + ux * head_half_w,
        );
        let arrow_right = (
            tip.0 - ux * head_len + uy * head_half_w,
            tip.1 - uy * head_len - ux * head_half_w,
        );
        let line_end = arrow_notch;
        let ctrl1 = (p0.0 + loop_reach, p0.1 - 16.0 * zoom);
        let ctrl2 = (line_end.0 + loop_reach, line_end.1);
        let label_pos = (
            0.125 * p0.0 + 0.375 * ctrl1.0 + 0.375 * ctrl2.0 + 0.125 * line_end.0,
            0.125 * p0.1 + 0.375 * ctrl1.1 + 0.375 * ctrl2.1 + 0.125 * line_end.1,
        );
        let cull_bounds = build_cull_bounds(
            &[p0, ctrl1, ctrl2, line_end, tip, arrow_left, arrow_right, arrow_notch],
            stroke_width + dot_radius + 4.0,
        );
        return EdgeGeometry {
            p0,
            ctrl1,
            ctrl2,
            line_end,
            tip,
            arrow_left,
            arrow_right,
            arrow_notch,
            label_pos,
            stroke_width,
            dot_radius,
            cull_bounds,
        };
    }

    // Clamp parallel port offsets strictly inside each card's straight edge span (world coords)
    let (wsx, wsy, src_lane_spacing) = clamp_port_to_side(
        anchors.sx,
        anchors.sy,
        anchors.source_side,
        anchors.src_pos,
        anchors.src_w,
        anchors.src_h,
        parallel_slot,
        parallel_total,
    );
    let (wtx, wty, dst_lane_spacing) = clamp_port_to_side(
        anchors.tx,
        anchors.ty,
        anchors.target_side,
        anchors.dst_pos,
        anchors.dst_w,
        anchors.dst_h,
        parallel_slot,
        parallel_total,
    );
    let actual_lane_spacing = src_lane_spacing.min(dst_lane_spacing);

    let (snx, sny) = anchors.source_side.normal();
    let (tnx, tny) = anchors.target_side.normal();

    let raw_p0 = (wsx * zoom + vp.x, wsy * zoom + vp.y);
    let raw_tip = (wtx * zoom + vp.x, wty * zoom + vp.y);
    let raw_dist = ((raw_tip.0 - raw_p0.0).powi(2) + (raw_tip.1 - raw_p0.1).powi(2)).sqrt();

    // Scale border clearances down cleanly when cards sit very close together
    let start_nudge = if anchors.cards_overlap {
        1.5 * zoom
    } else {
        (1.5 * zoom).min(raw_dist * 0.08)
    };
    let tip_gap = if anchors.cards_overlap {
        3.0 * zoom
    } else {
        (3.0 * zoom).min(raw_dist * 0.12)
    };

    let p0 = (raw_p0.0 + snx * start_nudge, raw_p0.1 + sny * start_nudge);
    let tip = (raw_tip.0 + tnx * tip_gap, raw_tip.1 + tny * tip_gap);

    let dx = tip.0 - p0.0;
    let dy = tip.1 - p0.1;
    let dist = (dx * dx + dy * dy).sqrt();

    // Inward target normal = clean perpendicular arrival axis into the target card side
    let ux = -tnx;
    let uy = -tny;

    // Clearance-aware arrowhead size so tight gaps never push line_end into the source card
    let base_head_len = (10.5 * zoom).clamp(5.0, 18.0);
    let head_len = if anchors.cards_overlap {
        base_head_len
    } else if dist < 24.0 * zoom {
        (dist * 0.44).clamp((3.5 * zoom).min(dist * 0.65), base_head_len)
    } else {
        base_head_len
    };
    let head_half_w = head_len * 0.46;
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
    let line_end = arrow_notch;

    // Shaft span from p0 to line_end
    let shaft_dx = line_end.0 - p0.0;
    let shaft_dy = line_end.1 - p0.1;
    let shaft_dist = (shaft_dx * shaft_dx + shaft_dy * shaft_dy).sqrt();

    // Signed projection of shaft onto arrival axis: if <= 0 or overlapping, route an outward detour arc!
    let forward_clearance = shaft_dx * ux + shaft_dy * uy;
    let needs_detour = anchors.cards_overlap || forward_clearance < 2.0 * zoom;

    let is_primarily_horizontal = shaft_dx.abs() >= shaft_dy.abs();
    // Canonical direction-independent lane axis so A->B and B->A separate cleanly instead of crossing:
    // horizontal edges separate vertically (+Y), vertical edges separate horizontally (+X).
    let (lane_axis_x, lane_axis_y) = if is_primarily_horizontal {
        (0.0_f32, 1.0_f32)
    } else {
        (1.0_f32, 0.0_f32)
    };

    let (ctrl1, ctrl2) = if needs_detour {
        let reach = (48.0 * zoom).max(dist * 0.45).min(140.0 * zoom);
        let bow_mag = if parallel_slot.abs() > 1e-3 {
            parallel_slot * 36.0 * zoom
        } else {
            -20.0 * zoom
        };
        let c1 = (
            p0.0 + snx * reach + lane_axis_x * bow_mag,
            p0.1 + sny * reach + lane_axis_y * bow_mag,
        );
        // Strictly behind line_end along -u (= target outward normal) so arrival tangent == u!
        let c2 = (line_end.0 - ux * reach, line_end.1 - uy * reach);
        (c1, c2)
    } else {
        // Direct smooth S-curve whose handle length respects the available shaft clearance
        // so ctrl1 never overshoots line_end and ctrl2 always stays strictly behind line_end along -u.
        let max_handle = (shaft_dist * 0.45).max(1.0 * zoom);
        let handle = (shaft_dist * 0.42).clamp((24.0 * zoom).min(max_handle), 140.0 * zoom);
        let handle_end = handle.min(forward_clearance.max(1.0 * zoom));
        // When parallel ports already have generous separation (>= 32px), keep shafts cleanly
        // parallel; if squeezed on crowded cards, fan curves outward along the canonical lane axis.
        let squeeze_gap = if parallel_total > 1 {
            (32.0 - actual_lane_spacing).max(0.0)
        } else {
            0.0
        };
        let bow = if squeeze_gap > 0.5 && parallel_slot.abs() > 1e-3 {
            parallel_slot * (squeeze_gap * 1.15 * zoom).min(shaft_dist * 0.3)
        } else {
            0.0
        };
        let c1 = (
            p0.0 + snx * handle + lane_axis_x * bow,
            p0.1 + sny * handle + lane_axis_y * bow,
        );
        let c2 = (line_end.0 - ux * handle_end, line_end.1 - uy * handle_end);
        (c1, c2)
    };

    // For primarily vertical parallel edges, stagger label t in canonical world-Y order
    // (accounting for up vs down shaft direction) so wide horizontal pills sit neatly one above the other.
    let label_t: f32 = if parallel_total > 1 && !is_primarily_horizontal {
        let dir_sign = if shaft_dy >= 0.0 { 1.0 } else { -1.0 };
        (0.5 + parallel_slot * dir_sign * 0.24).clamp(0.28, 0.72)
    } else {
        0.5
    };
    let mt = 1.0 - label_t;
    let label_pos = (
        mt * mt * mt * p0.0
            + 3.0 * mt * mt * label_t * ctrl1.0
            + 3.0 * mt * label_t * label_t * ctrl2.0
            + label_t * label_t * label_t * line_end.0,
        mt * mt * mt * p0.1
            + 3.0 * mt * mt * label_t * ctrl1.1
            + 3.0 * mt * label_t * label_t * ctrl2.1
            + label_t * label_t * label_t * line_end.1,
    );

    let cull_bounds = build_cull_bounds(
        &[p0, ctrl1, ctrl2, line_end, tip, arrow_left, arrow_right, arrow_notch],
        stroke_width + dot_radius + 4.0,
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
        stroke_width,
        dot_radius,
        cull_bounds,
    }
}

/// Base minimum horizontal & vertical clearances enforced by `/layout` between cards
/// so cards never touch and connecting arrows + label pills + arrowheads stay clearly readable.
pub const LAYOUT_MIN_GAP_X: f32 = 160.0;
pub const LAYOUT_MIN_GAP_Y: f32 = 104.0;
/// Maximum edge label pill width at 1x zoom (matches `canvas.rs` `.max_w(r(240.0))`).
pub const EDGE_LABEL_MAX_WIDTH: f32 = 240.0;

/// Estimate the rendered width of an edge label pill at 1x zoom (`text_xs` + horizontal padding).
pub fn estimate_edge_label_width(label: &str) -> f32 {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    ((trimmed.chars().count() as f32) * 7.4 + 22.0).clamp(48.0, EDGE_LABEL_MAX_WIDTH)
}

/// Minimum horizontal gap between two cards connected by an edge with `label` so the entire
/// label pill is readable and both the source dot and arrowhead tip remain clearly visible with margin.
pub fn required_edge_gap_x(label: &str) -> f32 {
    let pill_w = estimate_edge_label_width(label);
    if pill_w <= 0.0 {
        LAYOUT_MIN_GAP_X
    } else {
        LAYOUT_MIN_GAP_X.max(pill_w + 66.0)
    }
}

/// Minimum vertical gap between two cards connected by `parallel_count` edges so stacked
/// label pills and arrowhead tips remain clearly visible with light margin.
pub fn required_edge_gap_y(parallel_count: usize) -> f32 {
    let count = parallel_count.max(1) as f32;
    LAYOUT_MIN_GAP_Y.max(72.0 + count * 32.0)
}

/// Built-in top-bar slash commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashCommand {
    ExpandFull,
    Layout,
    Collapse,
    Fit,
    Create,
    Theme(neoneplay_storage::ThemeMode),
}

#[derive(Debug, Clone, Copy)]
pub struct SlashCommandDef {
    pub command: SlashCommand,
    pub name: &'static str,
    pub description: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandDef] = &[
    SlashCommandDef {
        command: SlashCommand::ExpandFull,
        name: "/expand-full",
        description: "Expand all cards on the canvas to full detail",
    },
    SlashCommandDef {
        command: SlashCommand::Layout,
        name: "/layout",
        description: "Auto-arrange cards for minimal edge distance and crossings",
    },
    SlashCommandDef {
        command: SlashCommand::Collapse,
        name: "/collapse",
        description: "Collapse all cards on the canvas to compact headers",
    },
    SlashCommandDef {
        command: SlashCommand::Fit,
        name: "/fit",
        description: "Fit and center all cards in the viewport",
    },
    SlashCommandDef {
        command: SlashCommand::Create,
        name: "/create",
        description: "Open the Create Logistics Object modal",
    },
    SlashCommandDef {
        command: SlashCommand::Theme(neoneplay_storage::ThemeMode::System),
        name: "/theme system",
        description: "Follow OS / browser theme automatically",
    },
    SlashCommandDef {
        command: SlashCommand::Theme(neoneplay_storage::ThemeMode::Light),
        name: "/theme light",
        description: "Switch interface to Light theme",
    },
    SlashCommandDef {
        command: SlashCommand::Theme(neoneplay_storage::ThemeMode::Dark),
        name: "/theme dark",
        description: "Switch interface to Dark theme",
    },
];

fn normalize_slash_query(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Return matching slash commands for a raw top-bar input starting with `/`.
pub fn matching_slash_commands(raw: &str) -> Vec<SlashCommandDef> {
    let q = normalize_slash_query(raw);
    if !q.starts_with('/') {
        return Vec::new();
    }
    if q == "/" {
        return SLASH_COMMANDS.to_vec();
    }
    SLASH_COMMANDS
        .iter()
        .copied()
        .filter(|def| def.name.starts_with(&q) || def.name.contains(&q[1..]))
        .collect()
}

/// Resolve a slash command string by exact name or unique prefix match.
pub fn resolve_slash_command(raw: &str) -> Option<SlashCommand> {
    let q = normalize_slash_query(raw);
    if !q.starts_with('/') {
        return None;
    }
    if let Some(exact) = SLASH_COMMANDS.iter().find(|def| def.name == q) {
        return Some(exact.command);
    }
    let prefix_matches: Vec<_> = SLASH_COMMANDS
        .iter()
        .filter(|def| def.name.starts_with(&q))
        .collect();
    if prefix_matches.len() == 1 {
        return Some(prefix_matches[0].command);
    }
    None
}

/// Tab-complete a `/command` input:
/// - If already an exact slash command, cycles to the next registered command.
/// - Otherwise completes to the first matching command.
/// - Returns `None` for non-command inputs so regular Tab navigation is unaffected.
pub fn tab_complete_slash_command(raw: &str) -> Option<&'static str> {
    let q = normalize_slash_query(raw);
    if !q.starts_with('/') {
        return None;
    }
    if let Some(idx) = SLASH_COMMANDS.iter().position(|def| def.name == q) {
        return Some(SLASH_COMMANDS[(idx + 1) % SLASH_COMMANDS.len()].name);
    }
    matching_slash_commands(&q).first().map(|def| def.name)
}

fn segments_properly_intersect(
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    d: (f32, f32),
) -> bool {
    let cross = |o: (f32, f32), p: (f32, f32), q: (f32, f32)| -> f32 {
        (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0)
    };
    let d1 = cross(a, b, c);
    let d2 = cross(a, b, d);
    let d3 = cross(c, d, a);
    let d4 = cross(c, d, b);
    const EPS: f32 = 1e-3;
    ((d1 > EPS && d2 < -EPS) || (d1 < -EPS && d2 > EPS))
        && ((d3 > EPS && d4 < -EPS) || (d3 < -EPS && d4 > EPS))
}

fn evaluate_component_layout(
    positions: &[CanvasPoint],
    heights: &[f32],
    undirected_edges: &[(usize, usize)],
) -> (usize, f32) {
    let centers: Vec<(f32, f32)> = positions
        .iter()
        .zip(heights.iter())
        .map(|(p, &h)| (p.x + CARD_WIDTH * 0.5, p.y + h * 0.5))
        .collect();

    let mut total_dist = 0.0_f32;
    for &(u, v) in undirected_edges {
        let dx = centers[v].0 - centers[u].0;
        let dy = centers[v].1 - centers[u].1;
        total_dist += (dx * dx + dy * dy).sqrt();
    }

    let mut crossings = 0usize;
    for i in 0..undirected_edges.len() {
        let (a, b) = undirected_edges[i];
        for &(c, d) in &undirected_edges[(i + 1)..] {
            if a == c || a == d || b == c || b == d {
                continue;
            }
            if segments_properly_intersect(centers[a], centers[b], centers[c], centers[d]) {
                crossings += 1;
            }
        }
    }
    (crossings, total_dist)
}

/// Iteratively separate all overlapping/too-close card rectangles using minimum-translation-vector
/// pushes so every pair maintains at least its required horizontal or vertical clearance
/// (wide enough for full edge label text, arrowheads, and a comfortable margin).
fn resolve_card_overlaps(
    positions: &mut [CanvasPoint],
    heights: &[f32],
    pair_min_gaps: &HashMap<(usize, usize), (f32, f32)>,
    max_iters: usize,
) {
    let n = positions.len();
    if n < 2 {
        return;
    }
    for _ in 0..max_iters {
        let mut any_overlap = false;
        for i in 0..n {
            for j in (i + 1)..n {
                let cix = positions[i].x + CARD_WIDTH * 0.5;
                let ciy = positions[i].y + heights[i] * 0.5;
                let cjx = positions[j].x + CARD_WIDTH * 0.5;
                let cjy = positions[j].y + heights[j] * 0.5;

                let (gap_x, gap_y) = pair_min_gaps
                    .get(&(i, j))
                    .copied()
                    .unwrap_or((LAYOUT_MIN_GAP_X, LAYOUT_MIN_GAP_Y));
                let req_dx = CARD_WIDTH + gap_x;
                let req_dy = (heights[i] + heights[j]) * 0.5 + gap_y;

                let dx = cjx - cix;
                let dy = cjy - ciy;
                let overlap_x = req_dx - dx.abs();
                let overlap_y = req_dy - dy.abs();

                if overlap_x > 0.01 && overlap_y > 0.01 {
                    any_overlap = true;
                    if overlap_x < overlap_y {
                        let push = (overlap_x * 0.5) + 0.5;
                        let dir = if dx >= 0.0 { 1.0 } else { -1.0 };
                        positions[i].x -= dir * push;
                        positions[j].x += dir * push;
                    } else {
                        let push = (overlap_y * 0.5) + 0.5;
                        let dir = if dy >= 0.0 { 1.0 } else { -1.0 };
                        positions[i].y -= dir * push;
                        positions[j].y += dir * push;
                    }
                }
            }
        }
        if !any_overlap {
            break;
        }
    }
}

/// Compute an optimal, non-overlapping graph layout for all cards on the canvas:
/// 1. Splits into connected components.
/// 2. Builds pseudo-peripheral layered ordering with barycenter + adjacent-swap crossing minimization.
/// 3. Refines with exact segment-crossing & total-edge-distance 2-opt swaps.
/// 4. Compacts connected cards toward neighbor centroids while enforcing minimum clearance and
///    refusing any step that increases edge crossings.
/// 5. Shelf-packs multiple components cleanly without overlap.
pub fn compute_optimal_layout(
    nodes: &HashMap<String, LoNodeState>,
    edges: &[CanvasEdge],
    measured_heights: &HashMap<String, f32>,
    adding_on_card: Option<&str>,
) -> HashMap<String, CanvasPoint> {
    if nodes.is_empty() {
        return HashMap::new();
    }

    let mut uris: Vec<String> = nodes.keys().cloned().collect();
    uris.sort();
    let n_total = uris.len();
    let uri_to_idx: HashMap<&str, usize> = uris
        .iter()
        .enumerate()
        .map(|(i, u)| (u.as_str(), i))
        .collect();

    let all_heights: Vec<f32> = uris
        .iter()
        .map(|u| {
            let node = &nodes[u];
            let is_adding = adding_on_card == Some(u.as_str());
            measured_heights
                .get(u)
                .copied()
                .unwrap_or_else(|| node.estimated_card_height(is_adding))
                .max(104.0)
        })
        .collect();

    // Build deduplicated undirected adjacency list + per-pair label/parallel gap requirements
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_total];
    let mut edge_set: HashSet<(usize, usize)> = HashSet::new();
    let mut global_pair_max_gap_x: HashMap<(usize, usize), f32> = HashMap::new();
    let mut global_pair_edge_count: HashMap<(usize, usize), usize> = HashMap::new();
    for e in edges {
        let (Some(&u), Some(&v)) = (
            uri_to_idx.get(e.source.as_str()),
            uri_to_idx.get(e.target.as_str()),
        ) else {
            continue;
        };
        if u == v {
            continue;
        }
        let pair = if u < v { (u, v) } else { (v, u) };
        let req_x = required_edge_gap_x(e.label.as_deref().unwrap_or(""));
        global_pair_max_gap_x
            .entry(pair)
            .and_modify(|cur| *cur = cur.max(req_x))
            .or_insert(req_x);
        *global_pair_edge_count.entry(pair).or_insert(0) += 1;
        if edge_set.insert(pair) {
            adj[u].push(v);
            adj[v].push(u);
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
    }

    // Find connected components
    let mut visited = vec![false; n_total];
    let mut components: Vec<Vec<usize>> = Vec::new();
    for start in 0..n_total {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        comp.sort_unstable();
        components.push(comp);
    }
    // Place largest connected components first
    components.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(&b[0])));

    // Layout each component independently, then shelf-pack
    let mut comp_results: Vec<(Vec<(usize, CanvasPoint)>, f32, f32)> = Vec::new();

    for comp in components {
        let m = comp.len();
        let local_heights: Vec<f32> = comp.iter().map(|&g| all_heights[g]).collect();
        if m == 1 {
            comp_results.push((
                vec![(comp[0], CanvasPoint { x: 0.0, y: 0.0 })],
                CARD_WIDTH,
                local_heights[0],
            ));
            continue;
        }

        let mut g2l: HashMap<usize, usize> = HashMap::with_capacity(m);
        for (li, &gi) in comp.iter().enumerate() {
            g2l.insert(gi, li);
        }
        let mut local_adj: Vec<Vec<usize>> = vec![Vec::new(); m];
        let mut local_edges: Vec<(usize, usize)> = Vec::new();
        let mut local_pair_gaps: HashMap<(usize, usize), (f32, f32)> = HashMap::new();
        for (li, &gi) in comp.iter().enumerate() {
            for &gj in &adj[gi] {
                if let Some(&lj) = g2l.get(&gj) {
                    local_adj[li].push(lj);
                    if li < lj {
                        local_edges.push((li, lj));
                        let gpair = if gi < gj { (gi, gj) } else { (gj, gi) };
                        let gx = global_pair_max_gap_x
                            .get(&gpair)
                            .copied()
                            .unwrap_or(LAYOUT_MIN_GAP_X);
                        let cnt = global_pair_edge_count.get(&gpair).copied().unwrap_or(1);
                        let gy = required_edge_gap_y(cnt);
                        local_pair_gaps.insert((li, lj), (gx, gy));
                    }
                }
            }
        }

        // Double-BFS to find a pseudo-peripheral start node so layers span the graph diameter cleanly
        let bfs_layers = |root: usize| -> Vec<usize> {
            let mut dist = vec![usize::MAX; m];
            let mut q = std::collections::VecDeque::new();
            dist[root] = 0;
            q.push_back(root);
            while let Some(u) = q.pop_front() {
                for &v in &local_adj[u] {
                    if dist[v] == usize::MAX {
                        dist[v] = dist[u] + 1;
                        q.push_back(v);
                    }
                }
            }
            dist
        };
        let min_deg_node = (0..m)
            .min_by_key(|&i| (local_adj[i].len(), i))
            .unwrap_or(0);
        let d1 = bfs_layers(min_deg_node);
        let far_node = (0..m)
            .max_by_key(|&i| (d1[i], std::cmp::Reverse(local_adj[i].len())))
            .unwrap_or(min_deg_node);
        let layer_of = bfs_layers(far_node);
        let max_layer = layer_of.iter().copied().max().unwrap_or(0);

        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
        for (i, &l) in layer_of.iter().enumerate() {
            layers[l].push(i);
        }

        // Barycenter sweeps + adjacent-swap crossing minimization between consecutive layers
        let mut pos_in_layer = vec![0usize; m];
        let refresh_pos = |layers: &[Vec<usize>], pos_in_layer: &mut [usize]| {
            for layer in layers {
                for (idx, &node) in layer.iter().enumerate() {
                    pos_in_layer[node] = idx;
                }
            }
        };
        refresh_pos(&layers, &mut pos_in_layer);

        for sweep in 0..8 {
            let forward = sweep % 2 == 0;
            let indices: Vec<usize> = if forward {
                (1..=max_layer).collect()
            } else {
                (0..max_layer).rev().collect()
            };
            for l in indices {
                let ref_layer = if forward { l - 1 } else { l + 1 };
                let mut scored: Vec<(f32, usize)> = layers[l]
                    .iter()
                    .map(|&u| {
                        let mut sum = 0.0_f32;
                        let mut cnt = 0usize;
                        for &v in &local_adj[u] {
                            if layer_of[v] == ref_layer {
                                sum += pos_in_layer[v] as f32;
                                cnt += 1;
                            }
                        }
                        let bary = if cnt > 0 {
                            sum / cnt as f32
                        } else {
                            pos_in_layer[u] as f32
                        };
                        (bary, u)
                    })
                    .collect();
                scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                layers[l] = scored.into_iter().map(|(_, u)| u).collect();
                refresh_pos(&layers, &mut pos_in_layer);
            }
        }

        // Initial layered coordinates with label-aware column widths and vertical neighbor alignment
        let mut positions = vec![CanvasPoint { x: 0.0, y: 0.0 }; m];
        let mut cur_layer_x = 0.0_f32;
        for (l, layer) in layers.iter().enumerate() {
            if l > 0 {
                let mut col_gap_x = LAYOUT_MIN_GAP_X;
                for &u in layer {
                    for &v in &local_adj[u] {
                        if layer_of[v] + 1 == l {
                            let lpair = if u < v { (u, v) } else { (v, u) };
                            if let Some(&(gx, _)) = local_pair_gaps.get(&lpair) {
                                col_gap_x = col_gap_x.max(gx);
                            }
                        }
                    }
                }
                cur_layer_x += CARD_WIDTH + col_gap_x;
            }
            let x = cur_layer_x;
            let total_h: f32 = layer.iter().map(|&u| local_heights[u]).sum::<f32>()
                + (layer.len().saturating_sub(1) as f32) * LAYOUT_MIN_GAP_Y;
            let desired_center_y = if l == 0 {
                0.0
            } else {
                let mut sum = 0.0_f32;
                let mut cnt = 0usize;
                for &u in layer {
                    for &v in &local_adj[u] {
                        if layer_of[v] + 1 == l {
                            sum += positions[v].y + local_heights[v] * 0.5;
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 { sum / cnt as f32 } else { 0.0 }
            };
            let mut cur_y = desired_center_y - total_h * 0.5;
            for &u in layer {
                positions[u] = CanvasPoint { x, y: cur_y };
                cur_y += local_heights[u] + LAYOUT_MIN_GAP_Y;
            }
        }
        resolve_card_overlaps(&mut positions, &local_heights, &local_pair_gaps, 40);

        let (mut best_cross, mut best_dist) =
            evaluate_component_layout(&positions, &local_heights, &local_edges);

        // 2-opt pairwise center-swap search to strictly eliminate crossings & shorten total edges
        if m <= 40 {
            for _pass in 0..4 {
                let mut improved = false;
                for i in 0..m {
                    for j in (i + 1)..m {
                        let mut candidate = positions.clone();
                        let ci = (
                            candidate[i].x + CARD_WIDTH * 0.5,
                            candidate[i].y + local_heights[i] * 0.5,
                        );
                        let cj = (
                            candidate[j].x + CARD_WIDTH * 0.5,
                            candidate[j].y + local_heights[j] * 0.5,
                        );
                        candidate[i] = CanvasPoint {
                            x: cj.0 - CARD_WIDTH * 0.5,
                            y: cj.1 - local_heights[i] * 0.5,
                        };
                        candidate[j] = CanvasPoint {
                            x: ci.0 - CARD_WIDTH * 0.5,
                            y: ci.1 - local_heights[j] * 0.5,
                        };
                        resolve_card_overlaps(&mut candidate, &local_heights, &local_pair_gaps, 30);
                        let (c_cross, c_dist) =
                            evaluate_component_layout(&candidate, &local_heights, &local_edges);
                        if c_cross < best_cross
                            || (c_cross == best_cross && c_dist < best_dist - 1.0)
                        {
                            positions = candidate;
                            best_cross = c_cross;
                            best_dist = c_dist;
                            improved = true;
                        }
                    }
                }
                if !improved {
                    break;
                }
            }
        }

        // Iterative neighbor-centroid compaction with crossing guard & hard non-overlap projection
        for _iter in 0..48 {
            let mut candidate = positions.clone();
            for i in 0..m {
                if local_adj[i].is_empty() {
                    continue;
                }
                let mut sum_x = 0.0_f32;
                let mut sum_y = 0.0_f32;
                for &v in &local_adj[i] {
                    sum_x += positions[v].x + CARD_WIDTH * 0.5;
                    sum_y += positions[v].y + local_heights[v] * 0.5;
                }
                let deg = local_adj[i].len() as f32;
                let target_x = sum_x / deg - CARD_WIDTH * 0.5;
                let target_y = sum_y / deg - local_heights[i] * 0.5;
                candidate[i].x += (target_x - positions[i].x) * 0.22;
                candidate[i].y += (target_y - positions[i].y) * 0.22;
            }
            resolve_card_overlaps(&mut candidate, &local_heights, &local_pair_gaps, 50);
            let (c_cross, c_dist) =
                evaluate_component_layout(&candidate, &local_heights, &local_edges);
            if c_cross < best_cross || (c_cross == best_cross && c_dist < best_dist - 0.5) {
                positions = candidate;
                best_cross = c_cross;
                best_dist = c_dist;
            } else {
                break;
            }
        }

        // Final strict overlap guarantee
        resolve_card_overlaps(&mut positions, &local_heights, &local_pair_gaps, 120);

        // Normalize component origin to (0, 0)
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (i, p) in positions.iter().enumerate() {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x + CARD_WIDTH);
            max_y = max_y.max(p.y + local_heights[i]);
        }
        let placed: Vec<(usize, CanvasPoint)> = comp
            .iter()
            .enumerate()
            .map(|(li, &gi)| {
                (
                    gi,
                    CanvasPoint {
                        x: positions[li].x - min_x,
                        y: positions[li].y - min_y,
                    },
                )
            })
            .collect();
        comp_results.push((placed, (max_x - min_x).max(CARD_WIDTH), (max_y - min_y).max(104.0)));
    }

    // Shelf-pack multiple disconnected components cleanly
    const COMP_GAP: f32 = 140.0;
    const MAX_SHELF_W: f32 = 1800.0;
    let mut out: HashMap<String, CanvasPoint> = HashMap::with_capacity(n_total);
    let mut cur_x = 80.0_f32;
    let mut cur_y = 120.0_f32;
    let mut row_h = 0.0_f32;

    for (placed, cw, ch) in comp_results {
        if cur_x > 80.0 && cur_x + cw > MAX_SHELF_W {
            cur_x = 80.0;
            cur_y += row_h + COMP_GAP;
            row_h = 0.0;
        }
        for (gi, pt) in placed {
            out.insert(
                uris[gi].clone(),
                CanvasPoint {
                    x: cur_x + pt.x,
                    y: cur_y + pt.y,
                },
            );
        }
        cur_x += cw + COMP_GAP;
        row_h = row_h.max(ch);
    }

    out
}

pub const MIN_SEARCH_LINKED_DEPTH: u32 = 1;
pub const MAX_SEARCH_LINKED_DEPTH: u32 = 10;

/// Parse and validate the configured linked-object search depth (1–10 hops).
pub fn parse_search_linked_depth(raw: &str) -> Result<u32, &'static str> {
    let trimmed = raw.trim();
    let depth = trimmed
        .parse::<u32>()
        .map_err(|_| "Enter a whole number of levels (1–10)")?;
    if !(MIN_SEARCH_LINKED_DEPTH..=MAX_SEARCH_LINKED_DEPTH).contains(&depth) {
        return Err("Linked search depth must be between 1 and 10 levels");
    }
    Ok(depth)
}

/// Cached linked Logistics Object discovered by background BFS crawling (not yet on canvas).
#[derive(Debug, Clone)]
pub struct LinkedSearchObject {
    pub uri: String,
    pub depth: u32,
    pub parent_uri: String,
    pub edge_label: String,
    pub predicate_iri: String,
    pub type_short: String,
    pub short_id: String,
    pub host_fallback: String,
    pub rows: Vec<PropertyRow>,
    pub links: Vec<PropertyLink>,
    pub raw_body_lower: String,
}

/// Single full-text search hit across loaded canvas cards or crawled linked objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub uri: String,
    pub type_short: String,
    pub short_id: String,
    /// `0` = already loaded on the canvas; `1..=N` = discovered via linked-object search.
    pub depth: u32,
    /// Concise snippet showing the best matched field and value.
    pub snippet: String,
    /// Lower rank sorts higher within the same depth bucket.
    pub rank: u8,
    /// Matched property row ID (or staged-add key), or `None` when the match is on the card header.
    pub matched_row_id: Option<String>,
}

/// Structured result of matching a query against a single object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullTextHit {
    pub rank: u8,
    pub snippet: String,
    pub matched_row_id: Option<String>,
}

/// Snapshot of canvas card & edge state for instant undo / redo (`Cmd+Z` / `Cmd+Shift+Z`).
#[derive(Debug, Clone)]
pub struct CanvasHistorySnapshot {
    pub description: String,
    pub nodes: HashMap<String, LoNodeState>,
    pub edges: Vec<CanvasEdge>,
    pub selected_nodes: HashSet<String>,
    pub selected_lo_uri: Option<String>,
}

/// Bounded undo / redo history stack for canvas edits (moves, opens, deletes, layouts, expansions).
#[derive(Debug, Default)]
pub struct CanvasUndoStack {
    pub undo: Vec<CanvasHistorySnapshot>,
    pub redo: Vec<CanvasHistorySnapshot>,
}

impl CanvasUndoStack {
    pub const MAX_ENTRIES: usize = 60;

    pub fn push(&mut self, snapshot: CanvasHistorySnapshot) {
        self.redo.clear();
        self.undo.push(snapshot);
        if self.undo.len() > Self::MAX_ENTRIES {
            let excess = self.undo.len() - Self::MAX_ENTRIES;
            self.undo.drain(0..excess);
        }
    }

    pub fn pop_undo(
        &mut self,
        current_nodes: HashMap<String, LoNodeState>,
        current_edges: Vec<CanvasEdge>,
        current_selected_nodes: HashSet<String>,
        current_selected_lo_uri: Option<String>,
    ) -> Option<CanvasHistorySnapshot> {
        let prev = self.undo.pop()?;
        self.redo.push(CanvasHistorySnapshot {
            description: prev.description.clone(),
            nodes: current_nodes,
            edges: current_edges,
            selected_nodes: current_selected_nodes,
            selected_lo_uri: current_selected_lo_uri,
        });
        Some(prev)
    }

    pub fn pop_redo(
        &mut self,
        current_nodes: HashMap<String, LoNodeState>,
        current_edges: Vec<CanvasEdge>,
        current_selected_nodes: HashSet<String>,
        current_selected_lo_uri: Option<String>,
    ) -> Option<CanvasHistorySnapshot> {
        let next = self.redo.pop()?;
        self.undo.push(CanvasHistorySnapshot {
            description: next.description.clone(),
            nodes: current_nodes,
            edges: current_edges,
            selected_nodes: current_selected_nodes,
            selected_lo_uri: current_selected_lo_uri,
        });
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// Active card drag operation (single card or multi-selected group moved in lockstep).
#[derive(Debug, Clone)]
pub struct CardDragState {
    pub start_world: CanvasPoint,
    pub initial_positions: Vec<(String, CanvasPoint)>,
}

/// Active marquee box selection dragged over empty canvas space.
#[derive(Debug, Clone)]
pub struct MarqueeSelection {
    pub start_screen: (f32, f32),
    pub current_screen: (f32, f32),
    /// Existing selection preserved when Shift was held at drag start.
    pub base_selection: HashSet<String>,
}

impl MarqueeSelection {
    /// Normalized screen-space bounding box `(left, top, width, height)`.
    pub fn screen_rect(&self) -> (f32, f32, f32, f32) {
        let min_x = self.start_screen.0.min(self.current_screen.0);
        let min_y = self.start_screen.1.min(self.current_screen.1);
        let max_x = self.start_screen.0.max(self.current_screen.0);
        let max_y = self.start_screen.1.max(self.current_screen.1);
        (min_x, min_y, max_x - min_x, max_y - min_y)
    }

    pub fn is_drag(&self) -> bool {
        let (_, _, w, h) = self.screen_rect();
        w >= 4.0 || h >= 4.0
    }
}

/// Return all card URIs whose world-space bounding box intersects the given screen-space marquee rect.
pub fn nodes_intersecting_screen_rect(
    nodes: &HashMap<String, LoNodeState>,
    measured_heights: &HashMap<String, f32>,
    adding_on_card: Option<&str>,
    viewport: CanvasViewport,
    screen_rect: (f32, f32, f32, f32),
) -> HashSet<String> {
    let vp = sanitize_viewport(viewport);
    let (sx, sy, sw, sh) = screen_rect;
    let wx0 = (sx - vp.x) / vp.zoom;
    let wy0 = (sy - vp.y) / vp.zoom;
    let wx1 = (sx + sw - vp.x) / vp.zoom;
    let wy1 = (sy + sh - vp.y) / vp.zoom;

    let mut out = HashSet::new();
    for (uri, node) in nodes {
        let is_adding = adding_on_card == Some(uri.as_str());
        let h = measured_heights
            .get(uri)
            .copied()
            .unwrap_or_else(|| node.estimated_card_height(is_adding));
        let nx0 = node.position.x;
        let ny0 = node.position.y;
        let nx1 = nx0 + CARD_WIDTH;
        let ny1 = ny0 + h;
        if nx1 >= wx0 && nx0 <= wx1 && ny1 >= wy0 && ny0 <= wy1 {
            out.insert(uri.clone());
        }
    }
    out
}

/// Active 2-second soft background pulse on a search-matched card line (or header when `row_id` is `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchLineHighlight {
    pub uri: String,
    pub row_id: Option<String>,
    pub seq: u64,
}

/// Deferred search focus waiting for a newly spawned linked object to finish loading.
#[derive(Debug, Clone)]
pub struct PendingSearchFocus {
    pub uri: String,
    pub query: String,
    pub matched_row_id: Option<String>,
}

/// Smooth 2-second very soft pulse curve in `[0.0, 1.0]` for normalized animation progress `t ∈ [0.0, 1.0]`.
/// Smoothly fades in from 0, breathes softly twice, and settles cleanly back to 0 at `t = 1.0`.
pub fn search_pulse_intensity(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return 0.0;
    }
    let edge_in = (t / 0.10).min(1.0);
    let edge_in_smooth = edge_in * edge_in * (3.0 - 2.0 * edge_in);
    let edge_out = ((1.0 - t) / 0.28).min(1.0);
    let edge_out_smooth = edge_out * edge_out * (3.0 - 2.0 * edge_out);
    let wave = 0.35 + 0.65 * (0.5 - 0.5 * (t * std::f32::consts::PI * 4.0).cos());
    (edge_in_smooth * edge_out_smooth * wave).clamp(0.0, 1.0)
}

/// Compute a centered, comfortably zoomed viewport framing a focused card cleanly below the header.
pub fn compute_focus_viewport(
    pos: CanvasPoint,
    card_w: f32,
    card_h: f32,
    vw: f32,
    vh: f32,
) -> CanvasViewport {
    let vw = vw.max(320.0);
    let vh = vh.max(240.0);
    let avail_w = (vw - 120.0).max(240.0);
    let avail_h = (vh - HEADER_HEIGHT - 96.0).max(200.0);
    let fit_w = (avail_w * 0.65) / card_w.max(120.0);
    let fit_h = avail_h / card_h.max(180.0);
    let target_zoom = fit_w.min(fit_h).clamp(0.85, 1.15);
    let cx_world = pos.x + card_w * 0.5;
    let cy_world = pos.y + card_h * 0.5;
    sanitize_viewport(CanvasViewport {
        x: vw * 0.5 - cx_world * target_zoom,
        y: HEADER_HEIGHT + (vh - HEADER_HEIGHT) * 0.5 - cy_world * target_zoom,
        zoom: target_zoom,
    })
}

fn truncate_snippet(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn match_full_text_core(
    query: &str,
    uri: &str,
    short_id: &str,
    type_short: &str,
    org_name: &str,
    rows: &[PropertyRow],
    staged: Option<&HashMap<String, StagedChange>>,
    raw_body_lower: &str,
) -> Option<FullTextHit> {
    let q_lower = query.trim().to_lowercase();
    if q_lower.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = q_lower.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let mut matched_tokens = vec![false; tokens.len()];
    let mut best_rank: Option<u8> = None;
    let mut best_snippet = String::new();
    let mut best_row_id: Option<String> = None;
    let mut best_row_hits: usize = 0;

    let mut consider = |rank: u8,
                        haystack_lower: &str,
                        row_id: Option<&str>,
                        snippet_fn: &dyn Fn() -> String| {
        let mut hit_count = 0usize;
        for (i, tok) in tokens.iter().enumerate() {
            if haystack_lower.contains(tok) {
                matched_tokens[i] = true;
                hit_count += 1;
            }
        }
        if hit_count > 0 {
            if let Some(rid) = row_id {
                if hit_count > best_row_hits {
                    best_row_hits = hit_count;
                    best_row_id = Some(rid.to_string());
                }
            }
            // Boost fields that contain ALL query tokens at once
            let effective_rank = if hit_count == tokens.len() {
                rank
            } else {
                rank.saturating_add(10)
            };
            if best_rank.is_none_or(|cur| effective_rank < cur) {
                best_rank = Some(effective_rank);
                best_snippet = snippet_fn();
            }
        }
    };

    let type_lower = type_short.to_lowercase();
    consider(0, &type_lower, None, &|| format!("Type: {type_short}"));

    let id_lower = short_id.to_lowercase();
    consider(1, &id_lower, None, &|| format!("ID: {short_id}"));

    let org_lower = org_name.to_lowercase();
    consider(2, &org_lower, None, &|| format!("Server: {org_name}"));

    for row in rows {
        let disp = format_display_value(row);
        let combined = format!(
            "{} {} {} {} {}",
            row.label, disp, row.value, row.predicate_iri, row.description
        )
        .to_lowercase();
        consider(3, &combined, Some(row.id.as_str()), &|| {
            truncate_snippet(&format!("{}: {}", row.label, disp), 72)
        });
    }

    if let Some(changes) = staged {
        for (key, ch) in changes {
            let combined = format!("{} {} {}", ch.label, ch.new_value, ch.old_value).to_lowercase();
            consider(3, &combined, Some(key.as_str()), &|| {
                let shown = if ch.new_value.is_empty() {
                    &ch.old_value
                } else {
                    &ch.new_value
                };
                truncate_snippet(&format!("{} (staged): {}", ch.label, shown), 72)
            });
        }
    }

    let uri_lower = uri.to_lowercase();
    consider(4, &uri_lower, None, &|| truncate_snippet(uri, 72));

    if !raw_body_lower.is_empty() {
        consider(5, raw_body_lower, None, &|| {
            // Extract a brief window around the first matched token in the JSON-LD body
            if let Some(pos) = raw_body_lower.find(tokens[0]) {
                let start = raw_body_lower[..pos]
                    .char_indices()
                    .rev()
                    .nth(18)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                let end = raw_body_lower[pos..]
                    .char_indices()
                    .nth(48)
                    .map(|(i, _)| pos + i)
                    .unwrap_or(raw_body_lower.len());
                truncate_snippet(&format!("…{}…", &raw_body_lower[start..end]), 72)
            } else {
                truncate_snippet(uri, 72)
            }
        });
    }

    if matched_tokens.iter().all(|&m| m) {
        Some(FullTextHit {
            rank: best_rank.unwrap_or(5),
            snippet: best_snippet,
            matched_row_id: best_row_id,
        })
    } else {
        None
    }
}

/// Full-text search matcher against a loaded canvas `LoNodeState`.
pub fn match_loaded_node_full_text(
    node: &LoNodeState,
    org_name: &str,
    query: &str,
) -> Option<FullTextHit> {
    match_full_text_core(
        query,
        &node.uri,
        node.short_id(),
        node.type_short_name(),
        org_name,
        &node.rows,
        Some(&node.staged_changes),
        &node.raw_body_lower_cached,
    )
}

/// Full-text search matcher against a crawled `LinkedSearchObject`.
pub fn match_linked_object_full_text(
    obj: &LinkedSearchObject,
    org_name: &str,
    query: &str,
) -> Option<FullTextHit> {
    match_full_text_core(
        query,
        &obj.uri,
        &obj.short_id,
        &obj.type_short,
        org_name,
        &obj.rows,
        None,
        &obj.raw_body_lower,
    )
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
        viewport: sanitize_viewport(viewport),
    }
}

/// Toast notification banner displayed at top-right below the header.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToastMessage {
    pub id: Uuid,
    pub text: String,
    pub is_error: bool,
    #[serde(skip)]
    pub hovered: bool,
    #[serde(skip)]
    pub timer_seq: u64,
    #[serde(skip)]
    pub dismissing: bool,
}

/// Persistent notification record stored indefinitely in the side Notification Center.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationEntry {
    pub id: Uuid,
    pub text: String,
    pub is_error: bool,
    pub timestamp: String,
}

pub const MIN_NOTIFICATION_TIMEOUT_SECS: u64 = 1;
pub const MAX_NOTIFICATION_TIMEOUT_SECS: u64 = 300;

/// Parse and validate a user-entered notification auto-dismiss duration (in seconds).
pub fn parse_notification_timeout_secs(raw: &str) -> Result<u64, &'static str> {
    let trimmed = raw.trim().trim_end_matches('s').trim();
    let secs = trimmed
        .parse::<u64>()
        .map_err(|_| "Enter a whole number of seconds (1–300)")?;
    if !(MIN_NOTIFICATION_TIMEOUT_SECS..=MAX_NOTIFICATION_TIMEOUT_SECS).contains(&secs) {
        return Err("Notification duration must be between 1 and 300 seconds");
    }
    Ok(secs)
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
    fn sanitize_and_zoom_repairs_zero_negative_and_nan_viewports() {
        let mut bad = CanvasViewport {
            x: f32::NAN,
            y: f32::INFINITY,
            zoom: 0.0,
        };
        assert!(zoom_viewport_at(&mut bad, 400.0, 300.0, 0.8));
        assert!(bad.x.is_finite() && bad.y.is_finite());
        assert!((bad.zoom - 0.8).abs() < 1e-4);

        let neg = sanitize_viewport(CanvasViewport {
            x: 10.0,
            y: 20.0,
            zoom: -3.0,
        });
        assert_eq!(neg.zoom, 1.0);
    }

    #[test]
    fn short_10px_gap_edge_arrives_forward_into_arrowhead_without_reversing() {
        // Two horizontally aligned cards with only a 10px gap
        let a = compute_floating_edge_anchors(
            CanvasPoint { x: 0.0, y: 0.0 },
            350.0,
            112.0,
            CanvasPoint { x: 360.0, y: 0.0 },
            350.0,
            112.0,
        );
        let geom = compute_edge_geometry(a, CanvasViewport::default(), 0.0, 1);

        // Shaft must stay forward: p0.x < ctrl1.x <= ctrl2.x < line_end.x < tip.x
        assert!(geom.p0.0 >= 350.0, "p0.x={}", geom.p0.0);
        assert!(geom.line_end.0 > geom.p0.0, "line_end must not fold back into source");
        assert!(geom.ctrl2.0 < geom.line_end.0, "ctrl2 must lie behind line_end along arrow axis");
        assert!(geom.tip.0 > geom.line_end.0, "tip must point right");
    }

    #[test]
    fn parallel_edge_ports_stay_strictly_inside_card_sides() {
        let a = compute_floating_edge_anchors(
            CanvasPoint { x: 0.0, y: 0.0 },
            350.0,
            100.0,
            CanvasPoint { x: 500.0, y: 80.0 },
            350.0,
            100.0,
        );
        for i in 0..8 {
            let slot = i as f32 - 3.5;
            let geom = compute_edge_geometry(a, CanvasViewport::default(), slot, 8);
            assert!(
                geom.p0.1 >= 15.9 && geom.p0.1 <= 84.1,
                "source port escaped card straight span: {}",
                geom.p0.1
            );
            assert!(
                geom.tip.1 >= 95.9 && geom.tip.1 <= 164.1,
                "target port escaped card straight span: {}",
                geom.tip.1
            );
        }
    }

    #[test]
    fn self_loop_creates_non_degenerate_external_loop() {
        let a = compute_self_loop_anchors(CanvasPoint { x: 100.0, y: 100.0 }, 350.0, 112.0);
        let geom = compute_edge_geometry(a, CanvasViewport::default(), 0.0, 1);
        assert!(geom.p0.1 < geom.tip.1, "self-loop departure and arrival ports must differ");
        assert!(geom.ctrl1.0 > geom.p0.0 + 30.0, "self-loop must arch outside the card");
        assert!(geom.ctrl2.0 > geom.line_end.0 + 30.0, "self-loop arrival must enter from right");
        assert!(geom.tip.0 < geom.line_end.0, "self-loop dart must point left into card");
    }

    #[test]
    fn floating_edge_anchors_hit_card_boundaries_with_sides() {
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
        let geom = compute_edge_geometry(v, CanvasViewport::default(), 0.0, 1);
        assert!(geom.tip.1 > geom.arrow_notch.1);
        assert!(geom.ctrl2.1 < geom.line_end.1);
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

    #[test]
    fn parses_and_validates_notification_timeout_secs() {
        assert_eq!(parse_notification_timeout_secs("10"), Ok(10));
        assert_eq!(parse_notification_timeout_secs(" 15s "), Ok(15));
        assert_eq!(parse_notification_timeout_secs("1"), Ok(1));
        assert_eq!(parse_notification_timeout_secs("300"), Ok(300));
        assert!(parse_notification_timeout_secs("0").is_err());
        assert!(parse_notification_timeout_secs("301").is_err());
        assert!(parse_notification_timeout_secs("-5").is_err());
        assert!(parse_notification_timeout_secs("abc").is_err());
    }

    #[test]
    fn quantizes_rem_size_to_half_pixel_steps() {
        assert_eq!(quantize_rem_size_px(1.0), 16.0);
        assert_eq!(quantize_rem_size_px(1.01), 16.0);
        assert_eq!(quantize_rem_size_px(1.02), 16.5);
        assert_eq!(quantize_rem_size_px(0.1), 4.0);
        assert_eq!(quantize_rem_size_px(5.0), 48.0);
    }

    #[test]
    fn mutual_bidirectional_edges_render_neatly_above_each_other() {
        // Two horizontally adjacent cards linking to each other: A -> B (slot -0.5) and B -> A (slot +0.5)
        let a_pos = CanvasPoint { x: 0.0, y: 100.0 };
        let b_pos = CanvasPoint { x: 520.0, y: 100.0 };
        let h = 104.0;
        let anchors_ab = compute_floating_edge_anchors(a_pos, CARD_WIDTH, h, b_pos, CARD_WIDTH, h);
        let anchors_ba = compute_floating_edge_anchors(b_pos, CARD_WIDTH, h, a_pos, CARD_WIDTH, h);

        let geom_ab = compute_edge_geometry(anchors_ab, CanvasViewport::default(), -0.5, 2);
        let geom_ba = compute_edge_geometry(anchors_ba, CanvasViewport::default(), 0.5, 2);

        // Arrows must sit neatly above each other (at least 30px vertical separation, never coinciding)
        assert!(
            geom_ab.p0.1 + 30.0 <= geom_ba.tip.1,
            "A->B ({}) and B->A ({}) should sit neatly above each other",
            geom_ab.p0.1,
            geom_ba.tip.1
        );
        assert!(
            (geom_ba.label_pos.1 - geom_ab.label_pos.1).abs() >= 30.0,
            "Bidirectional label pills must not overlap: ab={}, ba={}",
            geom_ab.label_pos.1,
            geom_ba.label_pos.1
        );

        // Vertically aligned mutual links: A above B
        let v_a = CanvasPoint { x: 100.0, y: 0.0 };
        let v_b = CanvasPoint { x: 100.0, y: 260.0 };
        let v_ab = compute_floating_edge_anchors(v_a, CARD_WIDTH, h, v_b, CARD_WIDTH, h);
        let v_ba = compute_floating_edge_anchors(v_b, CARD_WIDTH, h, v_a, CARD_WIDTH, h);
        let vg_ab = compute_edge_geometry(v_ab, CanvasViewport::default(), -0.5, 2);
        let vg_ba = compute_edge_geometry(v_ba, CanvasViewport::default(), 0.5, 2);
        assert!(
            (vg_ba.p0.0 - vg_ab.tip.0).abs() >= 48.0,
            "Vertical mutual arrows must separate horizontally"
        );
        assert!(
            (vg_ba.label_pos.1 - vg_ab.label_pos.1).abs() >= 12.0,
            "Vertical mutual label pills must stagger vertically"
        );
    }

    #[test]
    fn optimal_layout_eliminates_crossings_and_prevents_overlaps() {
        let mut nodes = HashMap::new();
        // Start with overlapping & twisted positions for a 4-cycle + extra branch
        let uris = [
            "http://ex/lo/a",
            "http://ex/lo/b",
            "http://ex/lo/c",
            "http://ex/lo/d",
            "http://ex/lo/e",
        ];
        for (i, u) in uris.iter().enumerate() {
            let mut n = LoNodeState::new((*u).to_string(), CanvasPoint { x: (i as f32) * 10.0, y: 0.0 });
            if i == 0 {
                n.expansion = ExpansionState::Expanded; // 500px tall card
            }
            nodes.insert((*u).to_string(), n);
        }
        let mk_edge = |s: &str, t: &str| CanvasEdge {
            id: format!("{s}->{t}"),
            source: s.to_string(),
            target: t.to_string(),
            label: Some("link".into()),
            predicate_iri: None,
        };
        let edges = vec![
            mk_edge(uris[0], uris[1]),
            mk_edge(uris[1], uris[2]),
            mk_edge(uris[2], uris[3]),
            mk_edge(uris[3], uris[0]),
            mk_edge(uris[0], uris[4]),
        ];

        let heights: HashMap<String, f32> = nodes
            .iter()
            .map(|(u, n)| (u.clone(), n.estimated_card_height(false)))
            .collect();
        let laid_out = compute_optimal_layout(&nodes, &edges, &heights, None);
        assert_eq!(laid_out.len(), uris.len());

        // Verify strict minimum clearance between every pair of cards
        for i in 0..uris.len() {
            for j in (i + 1)..uris.len() {
                let pi = laid_out[uris[i]];
                let pj = laid_out[uris[j]];
                let hi = heights[uris[i]];
                let hj = heights[uris[j]];
                let dx = ((pj.x + CARD_WIDTH * 0.5) - (pi.x + CARD_WIDTH * 0.5)).abs();
                let dy = ((pj.y + hj * 0.5) - (pi.y + hi * 0.5)).abs();
                let clear_x = dx >= CARD_WIDTH + LAYOUT_MIN_GAP_X - 1.5;
                let clear_y = dy >= (hi + hj) * 0.5 + LAYOUT_MIN_GAP_Y - 1.5;
                assert!(
                    clear_x || clear_y,
                    "Cards {} and {} are too close: dx={dx}, dy={dy}",
                    uris[i],
                    uris[j]
                );
            }
        }

        // Verify zero crossings for this planar graph
        let pos_vec: Vec<CanvasPoint> = uris.iter().map(|u| laid_out[*u]).collect();
        let h_vec: Vec<f32> = uris.iter().map(|u| heights[*u]).collect();
        let u_edges = vec![(0, 1), (1, 2), (2, 3), (0, 3), (0, 4)];
        let (crossings, _) = evaluate_component_layout(&pos_vec, &h_vec, &u_edges);
        assert_eq!(crossings, 0, "Expected 0 crossings for planar graph");
    }

    #[test]
    fn slash_command_matching_handles_exact_and_prefix() {
        assert_eq!(resolve_slash_command("/expand-full"), Some(SlashCommand::ExpandFull));
        assert_eq!(resolve_slash_command(" /LAYOUT "), Some(SlashCommand::Layout));
        assert_eq!(resolve_slash_command("/exp"), Some(SlashCommand::ExpandFull));
        assert_eq!(resolve_slash_command("/lay"), Some(SlashCommand::Layout));
        assert_eq!(resolve_slash_command("/unknown"), None);
        assert_eq!(matching_slash_commands("/").len(), SLASH_COMMANDS.len());
        assert_eq!(matching_slash_commands("/lay").len(), 1);
    }

    #[test]
    fn parses_linked_search_depth_and_matches_full_text() {
        assert_eq!(parse_search_linked_depth("3"), Ok(3));
        assert_eq!(parse_search_linked_depth(" 1 "), Ok(1));
        assert_eq!(parse_search_linked_depth("10"), Ok(10));
        assert!(parse_search_linked_depth("0").is_err());
        assert!(parse_search_linked_depth("11").is_err());
        assert!(parse_search_linked_depth("abc").is_err());

        let mut node = LoNodeState::new(
            "http://127.0.0.1:8081/logistics-objects/shipment-pharma-001".into(),
            CanvasPoint { x: 0.0, y: 0.0 },
        );
        node.type_short_cached = "Shipment".into();
        node.rows.push(PropertyRow {
            id: "r1".into(),
            parent_iri: node.uri.clone(),
            predicate_iri: "https://onerecord.iata.org/ns/cargo#goodsDescription".into(),
            label: "goodsDescription".into(),
            description: "Human readable description of cargo".into(),
            value: "Cold-chain Pharma Vaccine".into(),
            datatype_iri: "http://www.w3.org/2001/XMLSchema#string".into(),
            indentation: 0,
            array_index: 0,
            is_editable: true,
            is_external_lo: false,
            is_embedded_obj: false,
            is_url: false,
            is_valid: true,
            is_added: false,
        });
        node.raw_body_lower_cached = r#"{"specialhandling":"eli-battery"}"#.into();

        // Matches property value, property label, multi-word across fields, server org, and raw JSON-LD
        let hit_val = match_loaded_node_full_text(&node, "Airline NE:ONE", "vaccine").unwrap();
        assert!(hit_val.snippet.contains("goodsDescription"));
        assert_eq!(hit_val.matched_row_id.as_deref(), Some("r1"));
        assert_eq!(
            match_loaded_node_full_text(&node, "Airline NE:ONE", "goodsDescription")
                .unwrap()
                .matched_row_id
                .as_deref(),
            Some("r1")
        );
        assert_eq!(
            match_loaded_node_full_text(&node, "Airline NE:ONE", "airline pharma")
                .unwrap()
                .matched_row_id
                .as_deref(),
            Some("r1")
        );
        assert!(match_loaded_node_full_text(&node, "Airline NE:ONE", "eli-battery").is_some());
        assert_eq!(
            match_loaded_node_full_text(&node, "Airline NE:ONE", "Shipment")
                .unwrap()
                .matched_row_id,
            None
        );
        assert!(match_loaded_node_full_text(&node, "Airline NE:ONE", "nonexistent").is_none());

        // Slash command Tab completion & cycling
        assert_eq!(tab_complete_slash_command("/"), Some("/expand-full"));
        assert_eq!(tab_complete_slash_command("/exp"), Some("/expand-full"));
        assert_eq!(tab_complete_slash_command("/lay"), Some("/layout"));
        assert_eq!(tab_complete_slash_command("/cr"), Some("/create"));
        assert_eq!(resolve_slash_command("/create"), Some(SlashCommand::Create));
        assert_eq!(
            resolve_slash_command("/theme system"),
            Some(SlashCommand::Theme(neoneplay_storage::ThemeMode::System))
        );
        assert_eq!(
            resolve_slash_command("/theme   light"),
            Some(SlashCommand::Theme(neoneplay_storage::ThemeMode::Light))
        );
        assert_eq!(
            resolve_slash_command("/theme dark"),
            Some(SlashCommand::Theme(neoneplay_storage::ThemeMode::Dark))
        );
        assert_eq!(
            resolve_slash_command("/theme d"),
            Some(SlashCommand::Theme(neoneplay_storage::ThemeMode::Dark))
        );
        assert_eq!(tab_complete_slash_command("/theme"), Some("/theme system"));
        assert_eq!(tab_complete_slash_command("/theme l"), Some("/theme light"));
        assert_eq!(tab_complete_slash_command("/expand-full"), Some("/layout"));
        assert_eq!(tab_complete_slash_command("/fit"), Some("/create"));
        assert_eq!(tab_complete_slash_command("/theme dark"), Some("/expand-full"));
        assert_eq!(tab_complete_slash_command("shipment"), None);

        // Marquee rectangle intersects only cards overlapping its world-space bounds
        let mut nodes_map = HashMap::new();
        nodes_map.insert(
            "http://example.org/lo/1".to_string(),
            LoNodeState::new(
                "http://example.org/lo/1".to_string(),
                CanvasPoint { x: 100.0, y: 100.0 },
            ),
        );
        nodes_map.insert(
            "http://example.org/lo/2".to_string(),
            LoNodeState::new(
                "http://example.org/lo/2".to_string(),
                CanvasPoint { x: 520.0, y: 120.0 },
            ),
        );
        nodes_map.insert(
            "http://example.org/lo/3".to_string(),
            LoNodeState::new(
                "http://example.org/lo/3".to_string(),
                CanvasPoint { x: 1200.0, y: 800.0 },
            ),
        );
        let picked = nodes_intersecting_screen_rect(
            &nodes_map,
            &HashMap::new(),
            None,
            CanvasViewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            (80.0, 80.0, 600.0, 260.0),
        );
        assert!(picked.contains("http://example.org/lo/1"));
        assert!(picked.contains("http://example.org/lo/2"));
        assert!(!picked.contains("http://example.org/lo/3"));

        // Soft 2s search pulse curve starts at 0, peaks softly, and settles to 0
        assert_eq!(search_pulse_intensity(0.0), 0.0);
        assert!(search_pulse_intensity(0.25) > 0.7);
        assert!(search_pulse_intensity(0.75) > 0.5);
        assert_eq!(search_pulse_intensity(1.0), 0.0);

        // Focus viewport centers and zooms comfortably onto the target card
        let vp = compute_focus_viewport(
            CanvasPoint { x: 400.0, y: 200.0 },
            CARD_WIDTH,
            320.0,
            1280.0,
            800.0,
        );
        assert!(vp.zoom >= 0.85 && vp.zoom <= 1.15);
        let screen_cx = (400.0 + CARD_WIDTH * 0.5) * vp.zoom + vp.x;
        let screen_cy = (200.0 + 160.0) * vp.zoom + vp.y;
        assert!((screen_cx - 640.0).abs() < 1.0);
        assert!((screen_cy - (HEADER_HEIGHT + (800.0 - HEADER_HEIGHT) * 0.5)).abs() < 1.0);
    }

    #[test]
    fn label_aware_layout_and_canvas_undo_redo_stack() {
        // Label-aware minimum gap leaves full room for long arrow labels + arrowhead + margin
        let mut label_nodes = HashMap::new();
        label_nodes.insert(
            "http://example.org/lo/a".to_string(),
            LoNodeState::new(
                "http://example.org/lo/a".to_string(),
                CanvasPoint { x: 0.0, y: 0.0 },
            ),
        );
        label_nodes.insert(
            "http://example.org/lo/b".to_string(),
            LoNodeState::new(
                "http://example.org/lo/b".to_string(),
                CanvasPoint { x: 10.0, y: 0.0 },
            ),
        );
        let long_label = "handlingInstructions";
        let label_edges = vec![CanvasEdge {
            id: "e-long".into(),
            source: "http://example.org/lo/a".into(),
            target: "http://example.org/lo/b".into(),
            label: Some(long_label.into()),
            predicate_iri: None,
        }];
        let spaced = compute_optimal_layout(&label_nodes, &label_edges, &HashMap::new(), None);
        let pa = spaced["http://example.org/lo/a"];
        let pb = spaced["http://example.org/lo/b"];
        let h_card = label_nodes["http://example.org/lo/a"].estimated_card_height(false);
        let horiz_gap = (pb.x - pa.x).abs() - CARD_WIDTH;
        let vert_gap = (pb.y - pa.y).abs() - h_card;
        let expected_pill_w = estimate_edge_label_width(long_label);
        assert!(
            horiz_gap >= expected_pill_w + 60.0 || vert_gap >= required_edge_gap_y(1) - 1.0,
            "Expected either horizontal gap ({horiz_gap}) >= {} or vertical gap ({vert_gap}) >= {}",
            expected_pill_w + 60.0,
            required_edge_gap_y(1) - 1.0
        );
        // Verify the rendered edge geometry keeps the label pill cleanly clear of both cards & arrowhead
        let anchors = compute_floating_edge_anchors(pa, CARD_WIDTH, h_card, pb, CARD_WIDTH, h_card);
        let geom = compute_edge_geometry(
            anchors,
            CanvasViewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            0.0,
            1,
        );
        let dist_label_to_tip = ((geom.tip.0 - geom.label_pos.0).powi(2)
            + (geom.tip.1 - geom.label_pos.1).powi(2))
        .sqrt();
        assert!(
            dist_label_to_tip >= 45.0,
            "Arrowhead tip should sit cleanly outside label pill with breathing room (got {dist_label_to_tip}px)"
        );

        // Undo / redo stack restores prior canvas states and clears redo on new edits
        let mut stack = CanvasUndoStack::default();
        stack.push(CanvasHistorySnapshot {
            description: "Move card".into(),
            nodes: label_nodes.clone(),
            edges: label_edges.clone(),
            selected_nodes: HashSet::new(),
            selected_lo_uri: None,
        });
        let mut moved_nodes = label_nodes.clone();
        moved_nodes.get_mut("http://example.org/lo/a").unwrap().position.x = 500.0;
        let undone = stack
            .pop_undo(moved_nodes.clone(), label_edges.clone(), HashSet::new(), None)
            .unwrap();
        assert_eq!(undone.nodes["http://example.org/lo/a"].position.x, 0.0);
        let redone = stack
            .pop_redo(undone.nodes, undone.edges, HashSet::new(), None)
            .unwrap();
        assert_eq!(redone.nodes["http://example.org/lo/a"].position.x, 500.0);
    }
}
