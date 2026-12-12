use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Response returned when fetching a Logistics Object (`GET /logistics-objects/{id}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogisticsObjectResponse {
    pub uri: String,
    pub type_iri: Option<String>,
    pub revision: Option<u64>,
    pub latest_revision: Option<u64>,
    pub last_modified: Option<String>,
    /// Fully resolved JSON-LD body (with `@graph` blank nodes inlined).
    pub body: Value,
    /// Raw JSON-LD returned by the server.
    pub raw_body: Value,
}

/// Lightweight metadata returned by `HEAD /logistics-objects/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogisticsObjectHead {
    pub uri: String,
    pub type_iri: Option<String>,
    pub revision: Option<u64>,
    pub latest_revision: Option<u64>,
    pub last_modified: Option<String>,
}

/// A parsed `cargo:LogisticsEvent` or `cargo:StatusUpdateEvent` (Cargo 3.3.0).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogisticsEventRecord {
    pub uri: Option<String>,
    pub event_type: String,
    pub event_name: Option<String>,
    pub event_code: Option<String>,
    pub event_date: Option<String>,
    pub creation_date: Option<String>,
    pub event_time_type: Option<String>,
    pub recording_organization: Option<String>,
    pub event_for: Option<String>,
    // Cargo 3.3.0 StatusUpdateEvent fields:
    pub recorded_piece_count: Option<i64>,
    pub recorded_weight: Option<String>,
    pub recorded_volume: Option<String>,
    pub raw: Value,
}

/// Input for creating a `cargo:LogisticsEvent` or Cargo 3.3.0 `cargo:StatusUpdateEvent`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateLogisticsEventInput {
    pub is_status_update_event: bool,
    pub event_name: String,
    /// Code list URI or code (e.g., `https://onerecord.iata.org/ns/code-lists/EventCode#DEP` or `DEP`).
    pub event_code: String,
    pub event_date: DateTime<Utc>,
    /// e.g. `ACTUAL`, `ESTIMATED`, `PLANNED`, `REQUESTED`.
    pub event_time_type: String,
    pub recording_organization_uri: Option<String>,
    /// Cargo 3.3.0 `StatusUpdateEvent` optional fields:
    pub recorded_piece_count: Option<i64>,
    pub transport_movement_ref: Option<String>,
}

/// Parsed Audit Trail (`GET /logistics-objects/{id}/audit-trail`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditTrail {
    pub uri: Option<String>,
    pub latest_revision: Option<u64>,
    pub action_requests: Vec<ActionRequestSummary>,
    pub raw: Value,
}

/// ONE Record API 2.3.0 ActionRequest status enum.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RequestStatus {
    RequestPending,
    RequestAccepted,
    RequestRejected,
    RequestRevoked,
    RequestFailed,
}

impl RequestStatus {
    pub fn as_query_param(self) -> &'static str {
        match self {
            Self::RequestPending => "REQUEST_PENDING",
            Self::RequestAccepted => "REQUEST_ACCEPTED",
            Self::RequestRejected => "REQUEST_REJECTED",
            Self::RequestRevoked => "REQUEST_REVOKED",
            Self::RequestFailed => "REQUEST_FAILED",
        }
    }

    pub fn from_iri_or_str(s: &str) -> Self {
        let tail = s.rsplit_once('#').map(|(_, t)| t).unwrap_or(s);
        match tail {
            "REQUEST_ACCEPTED" => Self::RequestAccepted,
            "REQUEST_REJECTED" => Self::RequestRejected,
            "REQUEST_REVOKED" => Self::RequestRevoked,
            "REQUEST_FAILED" => Self::RequestFailed,
            _ => Self::RequestPending,
        }
    }
}

/// Summary of any ONE Record 2.3.0 `api:ActionRequest` (`ChangeRequest`, `SubscriptionRequest`, `AccessDelegationRequest`, `VerificationRequest`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionRequestSummary {
    pub uri: String,
    pub request_type: String,
    pub status: RequestStatus,
    pub requested_at: Option<String>,
    pub requested_by: Option<String>,
    pub revision: Option<u64>,
    pub description: Option<String>,
    pub target_lo_uri: Option<String>,
    pub raw: Value,
}

/// Input for creating a ONE Record 2.3.0 Subscription (`POST /subscriptions`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSubscriptionInput {
    pub subscriber_uri: String,
    /// `LOGISTICS_OBJECT_IDENTIFIER` or `LOGISTICS_OBJECT_TYPE`
    pub topic_type: String,
    pub topic: String,
    pub description: Option<String>,
    pub include_subscription_event_types: Vec<String>,
    pub send_logistics_object_body: bool,
    pub notify_request_status_change: bool,
}

/// Input for creating a ONE Record 2.3.0 Access Delegation (`POST /access-delegations`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAccessDelegationInput {
    pub logistics_object_uris: Vec<String>,
    pub is_requested_for_uri: String,
    /// e.g., `GET_LOGISTICS_OBJECT`, `PATCH_LOGISTICS_OBJECT`, `GET_LOGISTICS_EVENT`, `POST_LOGISTICS_EVENT`
    pub permissions: Vec<String>,
    pub description: Option<String>,
    pub notify_request_status_change: bool,
}

/// Input for creating a ONE Record 2.3.0 Verification Request (`POST /verification-requests`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateVerificationInput {
    pub logistics_object_uri: String,
    pub revision: u64,
    pub description: Option<String>,
    pub notify_request_status_change: bool,
}

/// Parsed ONE Record 2.3.0 `api:Error` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneRecordApiError {
    pub status_code: u16,
    pub title: String,
    pub details: Vec<String>,
    pub raw: Option<Value>,
}

/// Persisted / exportable canvas network document (backward-compatible with legacy ReactFlow `nf-*.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CanvasDocument {
    #[serde(default)]
    pub nodes: Vec<CanvasNode>,
    #[serde(default)]
    pub edges: Vec<CanvasEdge>,
    #[serde(default)]
    pub viewport: CanvasViewport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasNode {
    pub id: String,
    #[serde(default = "default_lo_type")]
    pub r#type: String,
    pub data: CanvasNodeData,
    pub position: CanvasPoint,
}

fn default_lo_type() -> String {
    "LO".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasNodeData {
    pub uri: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct CanvasPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate_iri: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CanvasViewport {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for CanvasViewport {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        }
    }
}
