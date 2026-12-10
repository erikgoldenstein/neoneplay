//! Live integration tests against a running NE:ONE v3.x server (IATA ONE Record 2026-07).
//!
//! Run with:
//!   NEONE_URL=http://localhost:8080 cargo test -p neoneplay-core --test neone_integration -- --ignored

use chrono::Utc;
use neoneplay_auth::{AuthCredentials, AuthMethod, ServerConfig, TokenManager};
use neoneplay_core::{
    CreateAccessDelegationInput, CreateLogisticsEventInput, CreateSubscriptionInput,
    CreateVerificationInput, OneRecordClient, RequestStatus, StagedChange, StagedOp,
    build_change_payload,
};
use neoneplay_ontology::{CARGO_NS, OntologyRegistry, XSD_NS};

fn build_client() -> (OneRecordClient, String) {
    let base_url =
        std::env::var("NEONE_URL").unwrap_or_else(|_| "http://localhost:8080".to_string());
    let tm = TokenManager::new(None);
    let mut srv = ServerConfig::new("NE:ONE Integration", base_url.clone(), "#51A3A3");
    srv.use_proxy = false;

    if let (Ok(token_url), Ok(client_id), Ok(client_secret)) = (
        std::env::var("NEONE_TOKEN_URL"),
        std::env::var("NEONE_CLIENT_ID"),
        std::env::var("NEONE_CLIENT_SECRET"),
    ) {
        srv.auth_method = AuthMethod::OAuth2ClientCredentials {
            token_url,
            client_id,
            scope: std::env::var("NEONE_SCOPE").unwrap_or_default(),
            audience: None,
        };
        let sid = srv.id;
        tm.upsert_server(srv);
        tm.set_credentials(
            sid,
            AuthCredentials {
                client_secret: Some(client_secret),
                ..Default::default()
            },
        );
    } else if let Ok(static_tok) = std::env::var("NEONE_BEARER_TOKEN") {
        srv.auth_method = AuthMethod::StaticBearer;
        let sid = srv.id;
        tm.upsert_server(srv);
        tm.set_credentials(
            sid,
            AuthCredentials {
                static_token: Some(static_tok),
                ..Default::default()
            },
        );
    } else {
        tm.upsert_server(srv);
    }

    (OneRecordClient::new(tm), base_url)
}

#[tokio::test]
#[ignore = "Requires a live NE:ONE v3.x server (set NEONE_URL)"]
async fn neone_server_information_discovery() {
    let (client, base_url) = build_client();
    let info = client
        .discover_server_info(&base_url)
        .await
        .expect("GET / ServerInformation must succeed on NE:ONE");
    assert!(
        !info.supported_api_versions.is_empty(),
        "Expected supported API versions from NE:ONE"
    );
}

#[tokio::test]
#[ignore = "Requires a live NE:ONE v3.x server (set NEONE_URL)"]
async fn neone_full_lifecycle_crud_patch_audit_events_bulk() {
    let (client, base_url) = build_client();
    let reg = OntologyRegistry::global();

    // 1. Create Shipment & Piece
    let shipment_uri = client
        .create_logistics_object(&base_url, "Shipment", None)
        .await
        .expect("POST /logistics-objects (Shipment) must succeed");
    let piece_uri = client
        .create_logistics_object(&base_url, "Piece", None)
        .await
        .expect("POST /logistics-objects (Piece) must succeed");

    // 2. GET & HEAD
    let head = client
        .head_logistics_object(&shipment_uri)
        .await
        .expect("HEAD LogisticsObject must succeed");
    assert!(head.latest_revision.unwrap_or(1) >= 1);

    let fetched = client
        .get_logistics_object(&shipment_uri, false, None)
        .await
        .expect("GET LogisticsObject must succeed");
    let rev = fetched.latest_revision.unwrap_or(1);

    // 3. PATCH (api:Change -> ChangeRequest) + Accept
    let change = build_change_payload(
        &shipment_uri,
        rev,
        Some("Integration test description update"),
        false,
        &[StagedChange {
            op: StagedOp::Add,
            parent_iri: shipment_uri.clone(),
            predicate_iri: format!("{CARGO_NS}goodsDescription"),
            label: "goodsDescription".into(),
            datatype_iri: format!("{XSD_NS}string"),
            old_value: String::new(),
            new_value: "Temperature-controlled pharmaceuticals".into(),
            embedded_class: None,
        }],
        reg,
    );
    let change_req_uri = client
        .patch_logistics_object(&shipment_uri, &change)
        .await
        .expect("PATCH LogisticsObject must return ChangeRequest Location");

    client
        .update_action_request_status(&change_req_uri, RequestStatus::RequestAccepted)
        .await
        .expect("Accepting ChangeRequest must succeed");

    // 4. Audit Trail
    let trail = client
        .get_audit_trail(&shipment_uri, None, None, None)
        .await
        .expect("GET /audit-trail must succeed");
    assert!(
        !trail.action_requests.is_empty(),
        "Audit trail should record the accepted ChangeRequest"
    );

    // 5. Create Cargo 3.3.0 StatusUpdateEvent & fetch events
    let event_input = CreateLogisticsEventInput {
        is_status_update_event: true,
        event_name: "Freight Departed".into(),
        event_code: "DEP".into(),
        event_date: Utc::now(),
        event_time_type: "ACTUAL".into(),
        recording_organization_uri: None,
        recorded_piece_count: Some(1),
        transport_movement_ref: Some("LH400".into()),
    };
    let _ev_uri = client
        .create_logistics_event(&shipment_uri, &event_input)
        .await
        .expect("POST /logistics-events must succeed");

    let events = client
        .get_logistics_events(&shipment_uri)
        .await
        .expect("GET /logistics-events must succeed");
    assert!(!events.is_empty());

    // 6. API 2.3.0 Bulk Logistics Events across Shipment + Piece
    let _ = client
        .create_bulk_logistics_events(&base_url, &[shipment_uri.clone(), piece_uri], &event_input)
        .await;

    // 7. Subscriptions, Access Delegations, Verification Requests
    let _ = client
        .create_subscription(
            &base_url,
            &CreateSubscriptionInput {
                subscriber_uri: base_url.clone(),
                topic_type: "LOGISTICS_OBJECT_IDENTIFIER".into(),
                topic: shipment_uri.clone(),
                description: Some("Integration test sub".into()),
                include_subscription_event_types: vec!["LOGISTICS_OBJECT_UPDATED".into()],
                send_logistics_object_body: false,
                notify_request_status_change: false,
            },
        )
        .await;

    let _ = client
        .create_access_delegation(
            &base_url,
            &CreateAccessDelegationInput {
                logistics_object_uris: vec![shipment_uri.clone()],
                is_requested_for_uri: format!("{base_url}/logistics-objects/partner-org"),
                permissions: vec!["GET_LOGISTICS_OBJECT".into()],
                description: Some("Integration test delegation".into()),
                notify_request_status_change: false,
            },
        )
        .await;

    let _ = client
        .create_verification_request(
            &base_url,
            &CreateVerificationInput {
                logistics_object_uri: shipment_uri,
                revision: rev,
                description: Some("Integration test verification".into()),
                notify_request_status_change: false,
            },
        )
        .await;
}
