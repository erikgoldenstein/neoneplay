use neoneplay_core::{
    ActionRequestSummary, AuditTrail, CanvasDocument, CanvasEdge, CanvasNode, CanvasNodeData,
    CanvasPoint, CanvasViewport, ChangeHistoryEntry, FieldDiff, LoSnapshot, LogisticsEventRecord,
    LogisticsObjectResponse, PropertyLink, PropertyRow, StagedChange,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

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
            Self::Closed => 112.0,
            Self::Folded => 340.0,
            Self::Expanded => 540.0,
        }
    }
}

pub const CARD_WIDTH: f32 = 350.0;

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
        }
    }

    pub fn type_short_name(&self) -> String {
        self.response
            .as_ref()
            .and_then(|r| r.type_iri.as_deref())
            .map(|t| {
                t.rsplit_once('#')
                    .or_else(|| t.rsplit_once('/'))
                    .map(|(_, s)| s)
                    .unwrap_or(t)
                    .to_string()
            })
            .unwrap_or_else(|| "...".to_string())
    }

    pub fn short_id(&self) -> String {
        let parts: Vec<_> = self.uri.split('/').collect();
        if parts.len() >= 2 {
            parts[parts.len() - 2..].join("/")
        } else {
            self.uri.clone()
        }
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

/// Geometry helper (ported 1-to-1 from ReactFlow `getEdgeParams` in `src/components/Canvas/Edge/utils.js`)
/// calculating floating intersection points on source & target card boundaries.
#[derive(Debug, Clone, Copy)]
pub struct FloatingEdgeAnchors {
    pub sx: f32,
    pub sy: f32,
    pub tx: f32,
    pub ty: f32,
}

pub fn compute_floating_edge_anchors(
    src_pos: CanvasPoint,
    src_w: f32,
    src_h: f32,
    dst_pos: CanvasPoint,
    dst_w: f32,
    dst_h: f32,
) -> FloatingEdgeAnchors {
    let (sx, sy) = rect_intersection(src_pos, src_w, src_h, dst_pos, dst_w, dst_h);
    let (tx, ty) = rect_intersection(dst_pos, dst_w, dst_h, src_pos, src_w, src_h);
    FloatingEdgeAnchors { sx, sy, tx, ty }
}

fn rect_intersection(
    from: CanvasPoint,
    fw: f32,
    fh: f32,
    to: CanvasPoint,
    tw: f32,
    th: f32,
) -> (f32, f32) {
    let w = fw / 2.0;
    let h = fh / 2.0;
    let x2 = from.x + w;
    let y2 = from.y + h;
    let x1 = to.x + tw / 2.0;
    let y1 = to.y + th / 2.0;

    let xx1 = (x1 - x2) / (2.0 * w) - (y1 - y2) / (2.0 * h);
    let yy1 = (x1 - x2) / (2.0 * w) + (y1 - y2) / (2.0 * h);
    let denom = xx1.abs() + yy1.abs();
    if denom < f32::EPSILON {
        return (x2, y2);
    }
    let a = 1.0 / denom;
    let xx3 = a * xx1;
    let yy3 = a * yy1;
    (w * (xx3 + yy3) + x2, h * (-xx3 + yy3) + y2)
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

/// Toast notification banner displayed briefly at bottom-right.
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
    fn floating_edge_anchors_hit_card_boundaries() {
        let a = compute_floating_edge_anchors(
            CanvasPoint { x: 0.0, y: 0.0 },
            350.0,
            112.0,
            CanvasPoint { x: 700.0, y: 0.0 },
            350.0,
            112.0,
        );
        // Horizontally aligned: source right edge (350, 56) -> target left edge (700, 56)
        assert!((a.sx - 350.0).abs() < 0.5);
        assert!((a.sy - 56.0).abs() < 0.5);
        assert!((a.tx - 700.0).abs() < 0.5);
        assert!((a.ty - 56.0).abs() < 0.5);
    }

    #[test]
    fn viewport_culling_rejects_offscreen_rects() {
        assert!(is_rect_in_viewport(100.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0));
        assert!(is_rect_in_viewport(-300.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0));
        assert!(!is_rect_in_viewport(-500.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0));
        assert!(!is_rect_in_viewport(1600.0, 100.0, 350.0, 112.0, 1400.0, 900.0, 80.0));
        assert!(!is_rect_in_viewport(100.0, 1100.0, 350.0, 112.0, 1400.0, 900.0, 80.0));
    }
}
