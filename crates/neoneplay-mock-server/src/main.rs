use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

const CARGO_NS: &str = "https://onerecord.iata.org/ns/cargo#";
const API_NS: &str = "https://onerecord.iata.org/ns/api#";
const LD_JSON: &str = "application/ld+json";

#[derive(Debug, Clone)]
struct StoredSnapshot {
    revision: u64,
    timestamp: DateTime<Utc>,
    body: Value,
}

#[derive(Debug, Clone)]
struct StoredLo {
    uri: String,
    type_iri: String,
    latest_revision: u64,
    last_modified: DateTime<Utc>,
    snapshots: Vec<StoredSnapshot>,
    events: Vec<Value>,
}

impl StoredLo {
    fn current_body(&self) -> &Value {
        &self.snapshots.last().unwrap().body
    }

    fn snapshot_at(&self, at: Option<&str>) -> &StoredSnapshot {
        if let Some(ts_str) = at {
            if let Ok(target) = DateTime::parse_from_rfc3339(ts_str) {
                let target_utc = target.with_timezone(&Utc);
                if let Some(found) = self
                    .snapshots
                    .iter()
                    .rev()
                    .find(|s| s.timestamp <= target_utc)
                {
                    return found;
                }
            }
        }
        self.snapshots.last().unwrap()
    }
}

#[derive(Debug, Clone)]
struct StoredActionRequest {
    uri: String,
    target_lo_uri: Option<String>,
    request_type: String,
    status: String,
    requested_at: DateTime<Utc>,
    description: String,
    revision: Option<u64>,
    change_payload: Option<Value>,
}

impl StoredActionRequest {
    fn to_jsonld(&self) -> Value {
        let mut obj = json!({
            "@context": { "api": API_NS, "cargo": CARGO_NS },
            "@id": self.uri,
            "@type": format!("{API_NS}{}", self.request_type),
            "https://onerecord.iata.org/ns/api#hasRequestStatus": {
                "@id": format!("{API_NS}{}", self.status)
            },
            "https://onerecord.iata.org/ns/api#isRequestedAt": {
                "@type": "http://www.w3.org/2001/XMLSchema#dateTime",
                "@value": self.requested_at.to_rfc3339()
            },
            "https://onerecord.iata.org/ns/api#isRequestedBy": {
                "@id": "http://127.0.0.1:8090/logistics-objects/org-airline-xyz"
            },
            "https://onerecord.iata.org/ns/api#hasDescription": self.description
        });
        if let Some(ref ch) = self.change_payload {
            obj["https://onerecord.iata.org/ns/api#hasChange"] = ch.clone();
        }
        if let Some(rev) = self.revision {
            obj["https://onerecord.iata.org/ns/api#hasRevision"] = json!({
                "@type": "http://www.w3.org/2001/XMLSchema#positiveInteger",
                "@value": rev.to_string()
            });
        }
        if let Some(ref lo) = self.target_lo_uri {
            obj["https://onerecord.iata.org/ns/api#hasLogisticsObject"] = json!({ "@id": lo });
        }
        obj
    }
}

#[derive(Clone)]
struct MockState {
    base_url: String,
    objects: Arc<RwLock<HashMap<String, StoredLo>>>,
    action_requests: Arc<RwLock<HashMap<String, StoredActionRequest>>>,
    subscriptions: Arc<RwLock<Vec<Value>>>,
    demo_counter: Arc<RwLock<u64>>,
}

impl MockState {
    fn seeded(base_url: String) -> Self {
        let now = Utc::now();
        let lo = |id: &str| format!("{base_url}/logistics-objects/{id}");

        let wb_uri = lo("waybill-020-12345675");
        let ship_uri = lo("shipment-pharma-001");
        let p1_uri = lo("piece-001");
        let p2_uri = lo("piece-002");
        let uld_uri = lo("uld-ake-12345lh");
        let flt_uri = lo("flight-lh400");
        let sec_uri = lo("security-decl-001");
        let org_uri = lo("org-airline-xyz");

        let mut objects = HashMap::new();

        // 1. Waybill
        objects.insert(
            "waybill-020-12345675".to_string(),
            StoredLo {
                uri: wb_uri.clone(),
                type_iri: format!("{CARGO_NS}Waybill"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(45),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(45),
                    body: json!({
                        "@id": wb_uri,
                        "@type": format!("{CARGO_NS}Waybill"),
                        "https://onerecord.iata.org/ns/cargo#waybillPrefix": "020",
                        "https://onerecord.iata.org/ns/cargo#waybillNumber": "12345675",
                        "https://onerecord.iata.org/ns/cargo#waybillType": { "@id": "https://onerecord.iata.org/ns/cargo#MASTER" },
                        "https://onerecord.iata.org/ns/cargo#agentReference": "AGT-FRA-2026-884",
                        "https://onerecord.iata.org/ns/cargo#shipment": { "@id": ship_uri },
                        "https://onerecord.iata.org/ns/cargo#involvedParties": [
                            {
                                "@id": "_:party_carrier",
                                "@type": format!("{CARGO_NS}Party"),
                                "https://onerecord.iata.org/ns/cargo#role": "CARRIER",
                                "https://onerecord.iata.org/ns/cargo#organization": { "@id": org_uri }
                            }
                        ]
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 2. Shipment (with 2 historical revisions + 3 events so Audit Trail, Time-Travel & Events work out of the box!)
        let ship_rev1 = json!({
            "@id": ship_uri,
            "@type": format!("{CARGO_NS}Shipment"),
            "https://onerecord.iata.org/ns/cargo#goodsDescription": "Pharmaceuticals (Draft)",
            "https://onerecord.iata.org/ns/cargo#totalPieceCount": {
                "@type": "http://www.w3.org/2001/XMLSchema#integer",
                "@value": "1"
            },
            "https://onerecord.iata.org/ns/cargo#waybill": { "@id": wb_uri },
            "https://onerecord.iata.org/ns/cargo#pieces": [{ "@id": p1_uri }]
        });
        let ship_rev2 = json!({
            "@id": ship_uri,
            "@type": format!("{CARGO_NS}Shipment"),
            "https://onerecord.iata.org/ns/cargo#goodsDescription": "Temperature-Controlled mRNA Vaccines (2-8°C)",
            "https://onerecord.iata.org/ns/cargo#totalPieceCount": {
                "@type": "http://www.w3.org/2001/XMLSchema#integer",
                "@value": "2"
            },
            "https://onerecord.iata.org/ns/cargo#totalGrossWeight": {
                "@id": "_:ship_wt",
                "@type": format!("{CARGO_NS}Value"),
                "https://onerecord.iata.org/ns/cargo#numericalValue": {
                    "@type": "http://www.w3.org/2001/XMLSchema#double",
                    "@value": "485.5"
                },
                "https://onerecord.iata.org/ns/cargo#unit": "KGM"
            },
            "https://onerecord.iata.org/ns/cargo#waybill": { "@id": wb_uri },
            "https://onerecord.iata.org/ns/cargo#pieces": [
                { "@id": p1_uri },
                { "@id": p2_uri }
            ],
            "https://onerecord.iata.org/ns/cargo#securityDeclarations": [{ "@id": sec_uri }]
        });
        objects.insert(
            "shipment-pharma-001".to_string(),
            StoredLo {
                uri: ship_uri.clone(),
                type_iri: format!("{CARGO_NS}Shipment"),
                latest_revision: 2,
                last_modified: now - Duration::minutes(12),
                snapshots: vec![
                    StoredSnapshot {
                        revision: 1,
                        timestamp: now - Duration::hours(2),
                        body: ship_rev1,
                    },
                    StoredSnapshot {
                        revision: 2,
                        timestamp: now - Duration::minutes(12),
                        body: ship_rev2,
                    },
                ],
                events: vec![
                    json!({
                        "@id": format!("{ship_uri}/logistics-events/ev-1"),
                        "@type": format!("{CARGO_NS}LogisticsEvent"),
                        "https://onerecord.iata.org/ns/cargo#eventName": "Freight Received from Shipper",
                        "https://onerecord.iata.org/ns/cargo#eventCode": { "@id": "https://onerecord.iata.org/ns/code-lists/EventCode#RCS" },
                        "https://onerecord.iata.org/ns/cargo#eventTimeType": { "@id": format!("{CARGO_NS}ACTUAL") },
                        "https://onerecord.iata.org/ns/cargo#eventDate": {
                            "@type": "http://www.w3.org/2001/XMLSchema#dateTime",
                            "@value": (now - Duration::hours(3)).to_rfc3339()
                        },
                        "https://onerecord.iata.org/ns/cargo#eventFor": { "@id": ship_uri }
                    }),
                    json!({
                        "@id": format!("{ship_uri}/logistics-events/ev-2"),
                        "@type": format!("{CARGO_NS}StatusUpdateEvent"),
                        "https://onerecord.iata.org/ns/cargo#eventName": "Departed Frankfurt (FRA)",
                        "https://onerecord.iata.org/ns/cargo#eventCode": { "@id": "https://onerecord.iata.org/ns/code-lists/StatusCode#DEP" },
                        "https://onerecord.iata.org/ns/cargo#eventTimeType": { "@id": format!("{CARGO_NS}ACTUAL") },
                        "https://onerecord.iata.org/ns/cargo#recordedPieceCount": {
                            "@type": "http://www.w3.org/2001/XMLSchema#integer",
                            "@value": "2"
                        },
                        "https://onerecord.iata.org/ns/cargo#transportMovementReference": "LH400",
                        "https://onerecord.iata.org/ns/cargo#eventDate": {
                            "@type": "http://www.w3.org/2001/XMLSchema#dateTime",
                            "@value": (now - Duration::minutes(35)).to_rfc3339()
                        },
                        "https://onerecord.iata.org/ns/cargo#eventFor": { "@id": ship_uri }
                    }),
                ],
            },
        );

        // 3. Piece 001
        objects.insert(
            "piece-001".to_string(),
            StoredLo {
                uri: p1_uri.clone(),
                type_iri: format!("{CARGO_NS}Piece"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(20),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(20),
                    body: json!({
                        "@id": p1_uri,
                        "@type": format!("{CARGO_NS}Piece"),
                        "https://onerecord.iata.org/ns/cargo#goodsDescription": "Cold-Chain Thermal Container #1 (4.2°C)",
                        "https://onerecord.iata.org/ns/cargo#coload": {
                            "@type": "http://www.w3.org/2001/XMLSchema#boolean",
                            "@value": "false"
                        },
                        "https://onerecord.iata.org/ns/cargo#grossWeight": {
                            "@id": "_:p1_wt",
                            "@type": format!("{CARGO_NS}Value"),
                            "https://onerecord.iata.org/ns/cargo#numericalValue": {
                                "@type": "http://www.w3.org/2001/XMLSchema#double",
                                "@value": "240.0"
                            },
                            "https://onerecord.iata.org/ns/cargo#unit": "KGM"
                        },
                        "https://onerecord.iata.org/ns/cargo#ofShipment": { "@id": ship_uri },
                        "https://onerecord.iata.org/ns/cargo#containedIn": { "@id": uld_uri }
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 4. Piece 002
        objects.insert(
            "piece-002".to_string(),
            StoredLo {
                uri: p2_uri.clone(),
                type_iri: format!("{CARGO_NS}Piece"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(18),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(18),
                    body: json!({
                        "@id": p2_uri,
                        "@type": format!("{CARGO_NS}Piece"),
                        "https://onerecord.iata.org/ns/cargo#goodsDescription": "Cold-Chain Thermal Container #2 (4.5°C)",
                        "https://onerecord.iata.org/ns/cargo#grossWeight": {
                            "@id": "_:p2_wt",
                            "@type": format!("{CARGO_NS}Value"),
                            "https://onerecord.iata.org/ns/cargo#numericalValue": {
                                "@type": "http://www.w3.org/2001/XMLSchema#double",
                                "@value": "245.5"
                            },
                            "https://onerecord.iata.org/ns/cargo#unit": "KGM"
                        },
                        "https://onerecord.iata.org/ns/cargo#ofShipment": { "@id": ship_uri },
                        "https://onerecord.iata.org/ns/cargo#containedIn": { "@id": uld_uri }
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 5. ULD
        objects.insert(
            "uld-ake-12345lh".to_string(),
            StoredLo {
                uri: uld_uri.clone(),
                type_iri: format!("{CARGO_NS}Uld"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(30),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(30),
                    body: json!({
                        "@id": uld_uri,
                        "@type": format!("{CARGO_NS}Uld"),
                        "https://onerecord.iata.org/ns/cargo#uldSerialNumber": "12345",
                        "https://onerecord.iata.org/ns/cargo#uldTypeCode": "AKE",
                        "https://onerecord.iata.org/ns/cargo#ownerCode": "LH",
                        "https://onerecord.iata.org/ns/cargo#loadedOn": { "@id": flt_uri }
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 6. TransportMovement (Flight LH400)
        objects.insert(
            "flight-lh400".to_string(),
            StoredLo {
                uri: flt_uri.clone(),
                type_iri: format!("{CARGO_NS}TransportMovement"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(35),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(35),
                    body: json!({
                        "@id": flt_uri,
                        "@type": format!("{CARGO_NS}TransportMovement"),
                        "https://onerecord.iata.org/ns/cargo#transportIdentifier": "LH400",
                        "https://onerecord.iata.org/ns/cargo#modeQualifier": "MAIN_CARRIAGE",
                        "https://onerecord.iata.org/ns/cargo#operatingParties": [{ "@id": org_uri }]
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 7. SecurityDeclaration (Cargo 3.3.0 link to Shipment)
        objects.insert(
            "security-decl-001".to_string(),
            StoredLo {
                uri: sec_uri.clone(),
                type_iri: format!("{CARGO_NS}SecurityDeclaration"),
                latest_revision: 1,
                last_modified: now - Duration::minutes(50),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::minutes(50),
                    body: json!({
                        "@id": sec_uri,
                        "@type": format!("{CARGO_NS}SecurityDeclaration"),
                        "https://onerecord.iata.org/ns/cargo#securityStatus": "SPX",
                        "https://onerecord.iata.org/ns/cargo#issuedForShipment": { "@id": ship_uri },
                        "https://onerecord.iata.org/ns/cargo#issuedBy": { "@id": org_uri }
                    }),
                }],
                events: Vec::new(),
            },
        );

        // 8. Organization
        objects.insert(
            "org-airline-xyz".to_string(),
            StoredLo {
                uri: org_uri.clone(),
                type_iri: format!("{CARGO_NS}Organization"),
                latest_revision: 1,
                last_modified: now - Duration::hours(5),
                snapshots: vec![StoredSnapshot {
                    revision: 1,
                    timestamp: now - Duration::hours(5),
                    body: json!({
                        "@id": org_uri,
                        "@type": format!("{CARGO_NS}Organization"),
                        "https://onerecord.iata.org/ns/cargo#name": "Airline XYZ Cargo",
                        "https://onerecord.iata.org/ns/cargo#basedAtLocation": {
                            "@id": "_:loc_fra",
                            "@type": format!("{CARGO_NS}Address"),
                            "https://onerecord.iata.org/ns/cargo#cityCode": "FRA",
                            "https://onerecord.iata.org/ns/cargo#cityName": "Frankfurt am Main"
                        }
                    }),
                }],
                events: Vec::new(),
            },
        );

        // Seeded ActionRequests (1 accepted historic change + 1 pending change request for testing)
        let mut action_requests = HashMap::new();
        let ar1_uri = format!("{base_url}/action-requests/ar-accepted-001");
        action_requests.insert(
            "ar-accepted-001".to_string(),
            StoredActionRequest {
                uri: ar1_uri,
                target_lo_uri: Some(ship_uri.clone()),
                request_type: "ChangeRequest".into(),
                status: "REQUEST_ACCEPTED".into(),
                requested_at: now - Duration::minutes(12),
                description: "Updated goodsDescription & added piece-002 + SecurityDeclaration".into(),
                revision: Some(2),
                change_payload: None,
            },
        );

        let ar2_uri = format!("{base_url}/action-requests/ar-pending-001");
        action_requests.insert(
            "ar-pending-001".to_string(),
            StoredActionRequest {
                uri: ar2_uri,
                target_lo_uri: Some(ship_uri),
                request_type: "ChangeRequest".into(),
                status: "REQUEST_PENDING".into(),
                requested_at: now - Duration::minutes(3),
                description: "Update goodsDescription to 'Priority Cold-Chain Vaccines (Verified)'".into(),
                revision: Some(2),
                change_payload: Some(json!({
                    "@type": "api:Change",
                    "api:hasDescription": "Update goodsDescription",
                    "api:hasRevision": { "@value": "2" },
                    "api:hasOperation": [
                        {
                            "api:op": { "@id": "api:ADD" },
                            "api:p": format!("{CARGO_NS}goodsDescription"),
                            "api:o": [{ "api:hasValue": "Priority Cold-Chain Vaccines (Verified)" }]
                        }
                    ]
                })),
            },
        );

        Self {
            base_url,
            objects: Arc::new(RwLock::new(objects)),
            action_requests: Arc::new(RwLock::new(action_requests)),
            subscriptions: Arc::new(RwLock::new(Vec::new())),
            demo_counter: Arc::new(RwLock::new(0)),
        }
    }

    /// Mutates a field on `piece-001` to simulate live external sensor/status updates!
    fn simulate_live_change(&self) -> Option<(String, u64)> {
        let mut cnt = self.demo_counter.write().unwrap();
        *cnt += 1;
        let step = *cnt;
        drop(cnt);

        let mut map = self.objects.write().unwrap();
        let piece = map.get_mut("piece-001")?;
        let mut next_body = piece.current_body().clone();
        let temp = 3.8 + ((step % 7) as f64) * 0.2;
        next_body["https://onerecord.iata.org/ns/cargo#goodsDescription"] =
            json!(format!("Cold-Chain Thermal Container #1 ({temp:.1}°C · tick #{step})"));
        let next_rev = piece.latest_revision + 1;
        let now = Utc::now();
        piece.latest_revision = next_rev;
        piece.last_modified = now;
        piece.snapshots.push(StoredSnapshot {
            revision: next_rev,
            timestamp: now,
            body: next_body,
        });
        Some((piece.uri.clone(), next_rev))
    }
}

fn ld_json_response(status: StatusCode, body: Value, extra_headers: &[(&str, String)]) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static(LD_JSON));
    for (k, v) in extra_headers {
        if let (Ok(hn), Ok(hv)) = (
            axum::http::header::HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            headers.insert(hn, hv);
        }
    }
    (status, headers, Json(body)).into_response()
}

/// `GET /` — ONE Record 2.3.0 ServerInformation
async fn get_server_info(State(state): State<MockState>) -> Response {
    let body = json!({
        "@context": { "api": API_NS },
        "@id": format!("{}/", state.base_url),
        "@type": format!("{API_NS}ServerInformation"),
        "https://onerecord.iata.org/ns/api#hasDataHolder": {
            "@id": format!("{}/logistics-objects/org-airline-xyz", state.base_url)
        },
        "https://onerecord.iata.org/ns/api#hasSupportedApiVersion": ["2.3.0"],
        "https://onerecord.iata.org/ns/api#hasSupportedContentType": [LD_JSON, "text/turtle"],
        "https://onerecord.iata.org/ns/api#hasSupportedOntology": [
            "https://onerecord.iata.org/ns/cargo/3.3.0",
            "https://onerecord.iata.org/ns/api/2.3.0",
            "https://airline.example.org/ns/cargo-ext/1.0.0"
        ]
    });
    ld_json_response(StatusCode::OK, body, &[])
}

/// `GET /logistics-objects` — Convenience list of seeded URIs for quick testing
async fn list_logistics_objects(State(state): State<MockState>) -> Response {
    let map = state.objects.read().unwrap();
    let mut uris: Vec<_> = map
        .values()
        .map(|lo| json!({ "uri": lo.uri, "type": lo.type_iri, "revision": lo.latest_revision }))
        .collect();
    uris.sort_by(|a, b| a["uri"].as_str().cmp(&b["uri"].as_str()));
    ld_json_response(StatusCode::OK, json!({ "logisticsObjects": uris }), &[])
}

/// `POST /logistics-objects`
async fn create_logistics_object(
    State(state): State<MockState>,
    Json(mut payload): Json<Value>,
) -> Response {
    let id = format!("lo-{}", &Uuid::new_v4().to_string()[..8]);
    let uri = format!("{}/logistics-objects/{id}", state.base_url);
    let type_iri = payload
        .get("@type")
        .and_then(Value::as_str)
        .map(|t| {
            if let Some(rest) = t.strip_prefix("cargo:") {
                format!("{CARGO_NS}{rest}")
            } else {
                t.to_string()
            }
        })
        .unwrap_or_else(|| format!("{CARGO_NS}LogisticsObject"));

    if let Some(obj) = payload.as_object_mut() {
        obj.insert("@id".into(), json!(uri));
        obj.insert("@type".into(), json!(type_iri));
    }

    let now = Utc::now();
    state.objects.write().unwrap().insert(
        id,
        StoredLo {
            uri: uri.clone(),
            type_iri,
            latest_revision: 1,
            last_modified: now,
            snapshots: vec![StoredSnapshot {
                revision: 1,
                timestamp: now,
                body: payload,
            }],
            events: Vec::new(),
        },
    );

    ld_json_response(StatusCode::CREATED, json!({ "@id": uri }), &[("location", uri)])
}

#[derive(Deserialize)]
struct GetLoQuery {
    at: Option<String>,
}

/// `GET /logistics-objects/{id}`
async fn get_logistics_object(
    State(state): State<MockState>,
    Path(id): Path<String>,
    Query(q): Query<GetLoQuery>,
) -> Response {
    let map = state.objects.read().unwrap();
    let Some(lo) = map.get(&id) else {
        return ld_json_response(
            StatusCode::NOT_FOUND,
            json!({
                "@type": format!("{API_NS}Error"),
                "https://onerecord.iata.org/ns/api#hasTitle": format!("Logistics Object '{id}' not found")
            }),
            &[],
        );
    };
    let snap = lo.snapshot_at(q.at.as_deref());
    ld_json_response(
        StatusCode::OK,
        snap.body.clone(),
        &[
            ("revision", snap.revision.to_string()),
            ("latest-revision", lo.latest_revision.to_string()),
            ("type", lo.type_iri.clone()),
            ("last-modified", snap.timestamp.to_rfc2822()),
        ],
    )
}

/// `HEAD /logistics-objects/{id}`
async fn head_logistics_object(
    State(state): State<MockState>,
    Path(id): Path<String>,
) -> Response {
    let map = state.objects.read().unwrap();
    let Some(lo) = map.get(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert("revision", HeaderValue::from_str(&lo.latest_revision.to_string()).unwrap());
    headers.insert("latest-revision", HeaderValue::from_str(&lo.latest_revision.to_string()).unwrap());
    headers.insert("type", HeaderValue::from_str(&lo.type_iri).unwrap());
    headers.insert("last-modified", HeaderValue::from_str(&lo.last_modified.to_rfc2822()).unwrap());
    (StatusCode::OK, headers).into_response()
}

/// `PATCH /logistics-objects/{id}` -> creates a ChangeRequest
async fn patch_logistics_object(
    State(state): State<MockState>,
    Path(id): Path<String>,
    Json(payload): Json<Value>,
) -> Response {
    let lo_uri = {
        let map = state.objects.read().unwrap();
        match map.get(&id) {
            Some(lo) => lo.uri.clone(),
            None => return StatusCode::NOT_FOUND.into_response(),
        }
    };
    let ar_id = format!("ar-{}", &Uuid::new_v4().to_string()[..8]);
    let ar_uri = format!("{}/action-requests/{ar_id}", state.base_url);
    let desc = payload
        .get("api:hasDescription")
        .and_then(Value::as_str)
        .unwrap_or("ChangeRequest")
        .to_string();

    state.action_requests.write().unwrap().insert(
        ar_id,
        StoredActionRequest {
            uri: ar_uri.clone(),
            target_lo_uri: Some(lo_uri),
            request_type: "ChangeRequest".into(),
            status: "REQUEST_PENDING".into(),
            requested_at: Utc::now(),
            description: desc,
            revision: None,
            change_payload: Some(payload),
        },
    );

    ld_json_response(
        StatusCode::CREATED,
        json!({ "@id": ar_uri }),
        &[("location", ar_uri)],
    )
}

/// `GET /logistics-objects/{id}/audit-trail`
async fn get_audit_trail(
    State(state): State<MockState>,
    Path(id): Path<String>,
) -> Response {
    let lo_uri = format!("{}/logistics-objects/{id}", state.base_url);
    let latest_rev = state
        .objects
        .read()
        .unwrap()
        .get(&id)
        .map(|l| l.latest_revision)
        .unwrap_or(1);

    let reqs: Vec<Value> = state
        .action_requests
        .read()
        .unwrap()
        .values()
        .filter(|ar| ar.target_lo_uri.as_deref() == Some(lo_uri.as_str()))
        .map(StoredActionRequest::to_jsonld)
        .collect();

    let body = json!({
        "@id": format!("{lo_uri}/audit-trail"),
        "@type": format!("{API_NS}AuditTrail"),
        "https://onerecord.iata.org/ns/api#hasLatestRevision": {
            "@type": "http://www.w3.org/2001/XMLSchema#positiveInteger",
            "@value": latest_rev.to_string()
        },
        "https://onerecord.iata.org/ns/api#hasChangeRequest": reqs
    });
    ld_json_response(StatusCode::OK, body, &[])
}

/// `GET /logistics-objects/{id}/logistics-events`
async fn get_logistics_events(
    State(state): State<MockState>,
    Path(id): Path<String>,
) -> Response {
    let map = state.objects.read().unwrap();
    let Some(lo) = map.get(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    ld_json_response(
        StatusCode::OK,
        json!({ "@graph": lo.events }),
        &[],
    )
}

/// `POST /logistics-objects/{id}/logistics-events`
async fn create_logistics_event(
    State(state): State<MockState>,
    Path(id): Path<String>,
    Json(mut payload): Json<Value>,
) -> Response {
    let mut map = state.objects.write().unwrap();
    let Some(lo) = map.get_mut(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ev_uri = format!("{}/logistics-events/ev-{}", lo.uri, lo.events.len() + 1);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("@id".into(), json!(ev_uri));
    }
    lo.events.push(payload);
    ld_json_response(
        StatusCode::CREATED,
        json!({ "@id": ev_uri }),
        &[("location", ev_uri)],
    )
}

/// `POST /logistics-events` — API 2.3.0 Bulk Logistics Events
async fn create_bulk_logistics_events(
    State(state): State<MockState>,
    Json(payload): Json<Value>,
) -> Response {
    let mut created = 0usize;
    if let Some(items) = payload.get("@graph").and_then(Value::as_array) {
        let mut map = state.objects.write().unwrap();
        for item in items {
            let target = item
                .get("cargo:eventFor")
                .or_else(|| item.get("https://onerecord.iata.org/ns/cargo#eventFor"))
                .and_then(|v| v.get("@id"))
                .and_then(Value::as_str);
            if let Some(uri) = target {
                if let Some(id) = uri.rsplit('/').next() {
                    if let Some(lo) = map.get_mut(id) {
                        lo.events.push(item.clone());
                        created += 1;
                    }
                }
            }
        }
    }
    ld_json_response(StatusCode::CREATED, json!({ "created": created }), &[])
}

/// `GET /action-requests/{id}`
async fn get_action_request(
    State(state): State<MockState>,
    Path(id): Path<String>,
) -> Response {
    let map = state.action_requests.read().unwrap();
    match map.get(&id) {
        Some(ar) => ld_json_response(StatusCode::OK, ar.to_jsonld(), &[]),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct StatusQuery {
    status: String,
}

/// `PATCH /action-requests/{id}?status=REQUEST_ACCEPTED|REQUEST_REJECTED`
async fn update_action_request(
    State(state): State<MockState>,
    Path(id): Path<String>,
    Query(q): Query<StatusQuery>,
) -> Response {
    let (target_lo, change_payload) = {
        let mut map = state.action_requests.write().unwrap();
        let Some(ar) = map.get_mut(&id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        ar.status = q.status.clone();
        (ar.target_lo_uri.clone(), ar.change_payload.clone())
    };

    // If accepted, apply the operations to the Logistics Object & create a new revision snapshot!
    if q.status == "REQUEST_ACCEPTED" {
        if let (Some(lo_uri), Some(ch)) = (target_lo, change_payload) {
            if let Some(lo_id) = lo_uri.rsplit('/').next() {
                let mut objs = state.objects.write().unwrap();
                if let Some(lo) = objs.get_mut(lo_id) {
                    let mut body = lo.current_body().clone();
                    if let (Some(body_map), Some(ops)) = (
                        body.as_object_mut(),
                        ch.get("api:hasOperation").and_then(Value::as_array),
                    ) {
                        apply_operations(body_map, ops);
                    }
                    let next_rev = lo.latest_revision + 1;
                    let now = Utc::now();
                    lo.latest_revision = next_rev;
                    lo.last_modified = now;
                    lo.snapshots.push(StoredSnapshot {
                        revision: next_rev,
                        timestamp: now,
                        body,
                    });
                    if let Some(ar) = state.action_requests.write().unwrap().get_mut(&id) {
                        ar.revision = Some(next_rev);
                    }
                }
            }
        }
    }

    StatusCode::NO_CONTENT.into_response()
}

fn apply_operations(body_map: &mut Map<String, Value>, ops: &[Value]) {
    for op in ops {
        let kind = op
            .get("api:op")
            .and_then(|v| v.get("@id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(pred) = op.get("api:p").and_then(Value::as_str) else {
            continue;
        };
        let val = op
            .get("api:o")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|o| o.get("api:hasValue"))
            .and_then(Value::as_str);

        if kind.ends_with("DELETE") {
            body_map.remove(pred);
        } else if kind.ends_with("ADD") {
            if let Some(v) = val {
                body_map.insert(pred.to_string(), json!(v));
            }
        }
    }
}

/// `DELETE /action-requests/{id}`
async fn delete_action_request(
    State(state): State<MockState>,
    Path(id): Path<String>,
) -> Response {
    if let Some(ar) = state.action_requests.write().unwrap().get_mut(&id) {
        ar.status = "REQUEST_REVOKED".into();
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn create_subscription(
    State(state): State<MockState>,
    Json(payload): Json<Value>,
) -> Response {
    state.subscriptions.write().unwrap().push(payload);
    let ar_id = format!("ar-sub-{}", &Uuid::new_v4().to_string()[..6]);
    let ar_uri = format!("{}/action-requests/{ar_id}", state.base_url);
    state.action_requests.write().unwrap().insert(
        ar_id,
        StoredActionRequest {
            uri: ar_uri.clone(),
            target_lo_uri: None,
            request_type: "SubscriptionRequest".into(),
            status: "REQUEST_ACCEPTED".into(),
            requested_at: Utc::now(),
            description: "Subscription created".into(),
            revision: None,
            change_payload: None,
        },
    );
    ld_json_response(StatusCode::CREATED, json!({ "@id": ar_uri }), &[("location", ar_uri)])
}

async fn get_subscriptions(State(state): State<MockState>) -> Response {
    let subs = state.subscriptions.read().unwrap().clone();
    ld_json_response(StatusCode::OK, json!({ "@graph": subs }), &[])
}

async fn create_access_delegation(State(state): State<MockState>) -> Response {
    let ar_id = format!("ar-del-{}", &Uuid::new_v4().to_string()[..6]);
    let ar_uri = format!("{}/action-requests/{ar_id}", state.base_url);
    state.action_requests.write().unwrap().insert(
        ar_id,
        StoredActionRequest {
            uri: ar_uri.clone(),
            target_lo_uri: None,
            request_type: "AccessDelegationRequest".into(),
            status: "REQUEST_PENDING".into(),
            requested_at: Utc::now(),
            description: "Access delegation requested".into(),
            revision: None,
            change_payload: None,
        },
    );
    ld_json_response(StatusCode::CREATED, json!({ "@id": ar_uri }), &[("location", ar_uri)])
}

async fn create_verification_request(State(state): State<MockState>) -> Response {
    let ar_id = format!("ar-ver-{}", &Uuid::new_v4().to_string()[..6]);
    let ar_uri = format!("{}/action-requests/{ar_id}", state.base_url);
    state.action_requests.write().unwrap().insert(
        ar_id,
        StoredActionRequest {
            uri: ar_uri.clone(),
            target_lo_uri: None,
            request_type: "VerificationRequest".into(),
            status: "REQUEST_PENDING".into(),
            requested_at: Utc::now(),
            description: "Verification requested".into(),
            revision: None,
            change_payload: None,
        },
    );
    ld_json_response(StatusCode::CREATED, json!({ "@id": ar_uri }), &[("location", ar_uri)])
}

/// `POST /_admin/reset` — Reset the mock server back to its initial seeded state.
async fn admin_reset(State(state): State<MockState>) -> Response {
    let fresh = MockState::seeded(state.base_url.clone());
    *state.objects.write().unwrap() = fresh.objects.read().unwrap().clone();
    *state.action_requests.write().unwrap() = fresh.action_requests.read().unwrap().clone();
    *state.subscriptions.write().unwrap() = Vec::new();
    *state.demo_counter.write().unwrap() = 0;
    ld_json_response(StatusCode::OK, json!({ "reset": true }), &[])
}

/// `POST /_demo/tick` — Trigger a live change on `piece-001` to test Live Watch & History diffs!
async fn demo_tick(State(state): State<MockState>) -> Response {
    match state.simulate_live_change() {
        Some((uri, rev)) => ld_json_response(
            StatusCode::OK,
            json!({ "updated": uri, "newRevision": rev }),
            &[],
        ),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "neoneplay_mock_server=info".into()),
        )
        .init();

    let port: u16 = std::env::var("NEONE_MOCK_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8090);
    let base_url = format!("http://127.0.0.1:{port}");
    let state = MockState::seeded(base_url.clone());

    // Optional automatic live-change ticker (enabled by default every 20s so Live Watch shows real changes!)
    let auto_tick = std::env::var("NEONE_MOCK_LIVE_TICKS")
        .map(|v| v != "0" && v != "false")
        .unwrap_or(true);
    if auto_tick {
        let ticker_state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(20));
            interval.tick().await; // skip immediate first tick
            loop {
                interval.tick().await;
                if let Some((uri, rev)) = ticker_state.simulate_live_change() {
                    tracing::info!("Live demo tick: updated {uri} -> rev {rev}");
                }
            }
        });
    }

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any)
        .expose_headers(Any);

    let app = Router::new()
        .route("/", get(get_server_info))
        .route(
            "/logistics-objects",
            get(list_logistics_objects).post(create_logistics_object),
        )
        .route(
            "/logistics-objects/{id}",
            get(get_logistics_object)
                .head(head_logistics_object)
                .patch(patch_logistics_object),
        )
        .route("/logistics-objects/{id}/audit-trail", get(get_audit_trail))
        .route(
            "/logistics-objects/{id}/logistics-events",
            get(get_logistics_events).post(create_logistics_event),
        )
        .route("/logistics-events", post(create_bulk_logistics_events))
        .route(
            "/action-requests/{id}",
            get(get_action_request)
                .patch(update_action_request)
                .delete(delete_action_request),
        )
        .route(
            "/subscriptions",
            get(get_subscriptions).post(create_subscription),
        )
        .route("/access-delegations", post(create_access_delegation))
        .route("/verification-requests", post(create_verification_request))
        .route("/_admin/reset", post(admin_reset))
        .route("/_demo/tick", post(demo_tick))
        .with_state(state)
        .layer(cors);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tracing::info!("NE:ONE 2026-07 Mock Server listening on http://{addr}");
    tracing::info!("Seeded starting URI: http://{addr}/logistics-objects/shipment-pharma-001");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
