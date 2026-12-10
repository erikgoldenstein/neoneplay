use chrono::Utc;
use neoneplay_auth::{ServerConfig, TokenManager};
use neoneplay_core::{
    CreateAccessDelegationInput, CreateLogisticsEventInput, CreateSubscriptionInput,
    CreateVerificationInput, OneRecordClient, RequestStatus, StagedChange, StagedOp,
    build_change_payload,
};
use neoneplay_ontology::{CARGO_NS, OntologyRegistry, XSD_NS};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Map, json};
use std::process::Command;
use std::time::Duration;

const DEFAULT_AIRLINE_URL: &str = "http://127.0.0.1:8081";
const DEFAULT_FORWARDER_URL: &str = "http://127.0.0.1:8082";

#[derive(Debug, Clone)]
struct CliArgs {
    command: String,
    duration: Duration,
    airline_url: String,
    forwarder_url: String,
    auto_accept: bool,
    seed: Option<u64>,
    reset_mode: String,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            command: "start".to_string(),
            duration: Duration::from_secs(120),
            airline_url: DEFAULT_AIRLINE_URL.to_string(),
            forwarder_url: DEFAULT_FORWARDER_URL.to_string(),
            auto_accept: true,
            seed: None,
            reset_mode: "auto".to_string(),
        }
    }
}

/// Parse human-friendly durations like `2min`, `2m`, `90s`, `1m30s`, `120`.
fn parse_duration(raw: &str) -> Result<Duration, String> {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return Err("Empty duration".into());
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Ok(Duration::from_secs(secs));
    }
    let normalized = s
        .replace("minutes", "m")
        .replace("minute", "m")
        .replace("mins", "m")
        .replace("min", "m")
        .replace("seconds", "s")
        .replace("second", "s")
        .replace("secs", "s")
        .replace("sec", "s");

    let mut total_secs: u64 = 0;
    let mut num_buf = String::new();
    for ch in normalized.chars() {
        if ch.is_ascii_digit() {
            num_buf.push(ch);
        } else if ch == 'm' {
            let n: u64 = num_buf
                .parse()
                .map_err(|_| format!("Invalid minute value in '{raw}'"))?;
            total_secs += n * 60;
            num_buf.clear();
        } else if ch == 's' {
            let n: u64 = num_buf
                .parse()
                .map_err(|_| format!("Invalid second value in '{raw}'"))?;
            total_secs += n;
            num_buf.clear();
        } else if !ch.is_whitespace() {
            return Err(format!("Unsupported duration format '{raw}'"));
        }
    }
    if !num_buf.is_empty() {
        let n: u64 = num_buf
            .parse()
            .map_err(|_| format!("Invalid trailing number in '{raw}'"))?;
        total_secs += n;
    }
    if total_secs == 0 {
        return Err("Duration must be > 0".into());
    }
    Ok(Duration::from_secs(total_secs))
}

/// Generate `count` sorted random offsets strictly inside `0..=total_duration`.
fn schedule_random_offsets(count: usize, total: Duration, seed: Option<u64>) -> Vec<Duration> {
    let mut rng: StdRng = match seed {
        Some(s) => StdRng::seed_from_u64(s),
        None => StdRng::from_entropy(),
    };
    let total_ms = total.as_millis().max(1) as u64;
    let mut offsets: Vec<u64> = (0..count)
        .map(|_| rng.gen_range(0..=total_ms))
        .collect();
    offsets.sort_unstable();
    offsets.into_iter().map(Duration::from_millis).collect()
}

fn parse_cli() -> Result<CliArgs, String> {
    let mut args = CliArgs::default();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "--help" || raw[0] == "-h" {
        print_usage();
        std::process::exit(0);
    }

    let mut i = 0;
    if !raw[0].starts_with('-') {
        args.command = raw[0].clone();
        i = 1;
    }
    while i < raw.len() {
        match raw[i].as_str() {
            "--duration" | "-d" => {
                i += 1;
                let v = raw.get(i).ok_or("--duration requires a value (e.g. 2min)")?;
                args.duration = parse_duration(v)?;
            }
            "--airline-url" => {
                i += 1;
                args.airline_url = raw
                    .get(i)
                    .ok_or("--airline-url requires a URL")?
                    .trim_end_matches('/')
                    .to_string();
            }
            "--forwarder-url" => {
                i += 1;
                args.forwarder_url = raw
                    .get(i)
                    .ok_or("--forwarder-url requires a URL")?
                    .trim_end_matches('/')
                    .to_string();
            }
            "--seed" => {
                i += 1;
                let v = raw.get(i).ok_or("--seed requires an integer")?;
                args.seed = Some(v.parse::<u64>().map_err(|_| "Invalid --seed")?);
            }
            "--no-auto-accept" => args.auto_accept = false,
            "--docker" => args.reset_mode = "docker".to_string(),
            "--mock" => args.reset_mode = "mock".to_string(),
            "--help" | "-h" => {
                print_usage();
                std::process::exit(0);
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(args)
}

fn print_usage() {
    println!(
        r#"NE:ONE Play Two-Server Live Interaction Scenario CLI

USAGE:
  neoneplay-scenario <COMMAND> [OPTIONS]

COMMANDS:
  start     Seed both NE:ONE servers and execute 20 cross-server ONE Record 2026-07
            interactions at random offsets within --duration
  seed      Create only the initial cross-linked baseline objects on both servers
  reset     Reset both servers to a clean state (Docker NE:ONE stack or local mock servers)

OPTIONS:
  -d, --duration <DUR>       Total scenario duration (e.g. 2min, 90s, 1m30s) [default: 2min]
      --airline-url <URL>    Server A (Airline) base URL   [default: http://127.0.0.1:8081]
      --forwarder-url <URL>  Server B (Forwarder) base URL [default: http://127.0.0.1:8082]
      --seed <U64>           Optional RNG seed for reproducible random timings
      --no-auto-accept       Leave PATCH ChangeRequests pending instead of auto-accepting
      --docker / --mock      Force reset backend (default: auto-detect)
"#
    );
}

struct BaselineObjects {
    airline_org: String,
    #[allow(dead_code)]
    forwarder_org: String,
    waybill: String,
    shipment: String,
    piece_1: String,
    uld: Option<String>,
    flight: Option<String>,
    pieces: Vec<String>,
}

fn make_client(airline_url: &str, forwarder_url: &str) -> OneRecordClient {
    let tm = TokenManager::new(None);
    let mut s1 = ServerConfig::new("Airline NE:ONE", airline_url, "#DD7373");
    s1.use_proxy = false;
    let mut s2 = ServerConfig::new("Forwarder NE:ONE", forwarder_url, "#EAD94C");
    s2.use_proxy = false;
    tm.upsert_server(s1);
    tm.upsert_server(s2);
    OneRecordClient::new(tm)
}

async fn patch_and_maybe_accept(
    client: &OneRecordClient,
    lo_uri: &str,
    desc: &str,
    changes: &[StagedChange],
    auto_accept: bool,
) -> Result<String, String> {
    let lo = client
        .get_logistics_object(lo_uri, false, None)
        .await
        .map_err(|e| format!("GET {lo_uri} failed: {e}"))?;
    let rev = lo.latest_revision.unwrap_or(1);
    let payload = build_change_payload(
        lo_uri,
        rev,
        Some(desc),
        false,
        changes,
        OntologyRegistry::global(),
    );
    let ar_uri = client
        .patch_logistics_object(lo_uri, &payload)
        .await
        .map_err(|e| format!("PATCH {lo_uri} failed: {e}"))?;
    if auto_accept {
        client
            .update_action_request_status(&ar_uri, RequestStatus::RequestAccepted)
            .await
            .map_err(|e| format!("ACCEPT {ar_uri} failed: {e}"))?;
    }
    Ok(ar_uri)
}

async fn seed_baseline(
    client: &OneRecordClient,
    airline_url: &str,
    forwarder_url: &str,
) -> Result<BaselineObjects, String> {
    let mut airline_org_fields = Map::new();
    airline_org_fields.insert("cargo:name".into(), json!("Lufthansa Cargo Demo (Airline)"));
    let airline_org = client
        .create_logistics_object(airline_url, "Organization", Some(airline_org_fields))
        .await
        .map_err(|e| format!("Create Airline Org failed: {e}"))?;

    let mut fwd_org_fields = Map::new();
    fwd_org_fields.insert("cargo:name".into(), json!("Global Freight Forwarder Demo"));
    let forwarder_org = client
        .create_logistics_object(forwarder_url, "Organization", Some(fwd_org_fields))
        .await
        .map_err(|e| format!("Create Forwarder Org failed: {e}"))?;

    let mut p1_fields = Map::new();
    p1_fields.insert(
        "cargo:goodsDescription".into(),
        json!("Cold-Chain Pharma Pallet #1 (4.1°C)"),
    );
    let piece_1 = client
        .create_logistics_object(forwarder_url, "Piece", Some(p1_fields))
        .await
        .map_err(|e| format!("Create Piece #1 failed: {e}"))?;

    let mut ship_fields = Map::new();
    ship_fields.insert(
        "cargo:goodsDescription".into(),
        json!("Temperature-Controlled Pharmaceuticals (FRA -> JFK)"),
    );
    ship_fields.insert("cargo:pieces".into(), json!([{ "@id": piece_1 }]));
    let shipment = client
        .create_logistics_object(forwarder_url, "Shipment", Some(ship_fields))
        .await
        .map_err(|e| format!("Create Shipment failed: {e}"))?;

    let mut wb_fields = Map::new();
    wb_fields.insert("cargo:waybillPrefix".into(), json!("020"));
    wb_fields.insert("cargo:waybillNumber".into(), json!("88442211"));
    wb_fields.insert("cargo:shipment".into(), json!({ "@id": shipment }));
    let waybill = client
        .create_logistics_object(forwarder_url, "Waybill", Some(wb_fields))
        .await
        .map_err(|e| format!("Create Waybill failed: {e}"))?;

    println!("==================================================================");
    println!("  Seeded 2-Server ONE Record 2026-07 Baseline");
    println!("  Server A (Airline):   {airline_url}");
    println!("  Server B (Forwarder): {forwarder_url}");
    println!("------------------------------------------------------------------");
    println!("  Waybill (Forwarder):  {waybill}");
    println!("  Shipment (Forwarder): {shipment}");
    println!("  Piece #1 (Forwarder): {piece_1}");
    println!("  Airline Org:          {airline_org}");
    println!("  Forwarder Org:        {forwarder_org}");
    println!("==================================================================");

    Ok(BaselineObjects {
        airline_org,
        forwarder_org,
        waybill,
        shipment,
        piece_1: piece_1.clone(),
        uld: None,
        flight: None,
        pieces: vec![piece_1],
    })
}

async fn execute_step(
    step: usize,
    client: &OneRecordClient,
    airline_url: &str,
    forwarder_url: &str,
    auto_accept: bool,
    ctx: &mut BaselineObjects,
) -> Result<String, String> {
    match step {
        0 => {
            // Forwarder creates Piece #2 and PATCHes Shipment to link it
            let mut f = Map::new();
            f.insert("cargo:goodsDescription".into(), json!("Cold-Chain Pharma Pallet #2 (4.3°C)"));
            let p2 = client
                .create_logistics_object(forwarder_url, "Piece", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            patch_and_maybe_accept(
                client,
                &ctx.shipment,
                "Forwarder adds Piece #2 to Shipment",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.shipment.clone(),
                    predicate_iri: format!("{CARGO_NS}pieces"),
                    label: "pieces".into(),
                    datatype_iri: format!("{XSD_NS}anyURI"),
                    old_value: String::new(),
                    new_value: p2.clone(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            ctx.pieces.push(p2.clone());
            Ok(format!("[Forwarder] Created Piece #2 ({p2}) and linked to Shipment"))
        }
        1 => {
            // Airline creates ULD on Airline server
            let mut f = Map::new();
            f.insert("cargo:uldSerialNumber".into(), json!("54321"));
            f.insert("cargo:uldTypeCode".into(), json!("AKE"));
            let uld = client
                .create_logistics_object(airline_url, "Uld", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            ctx.uld = Some(uld.clone());
            Ok(format!("[Airline] Created ULD AKE-54321 ({uld})"))
        }
        2 => {
            // Airline PATCHes Forwarder's Piece #1 -> links containedIn to Airline's ULD!
            let uld = ctx.uld.clone().unwrap_or_else(|| ctx.airline_org.clone());
            patch_and_maybe_accept(
                client,
                &ctx.piece_1,
                "Airline assigns Piece #1 into ULD",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.piece_1.clone(),
                    predicate_iri: format!("{CARGO_NS}containedIn"),
                    label: "containedIn".into(),
                    datatype_iri: format!("{XSD_NS}anyURI"),
                    old_value: String::new(),
                    new_value: uld.clone(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            Ok(format!("[Airline -> Forwarder] Linked Piece #1 -> ULD ({uld})"))
        }
        3 => {
            // Airline creates Flight LH400 TransportMovement
            let mut f = Map::new();
            f.insert("cargo:transportIdentifier".into(), json!("LH400"));
            f.insert("cargo:modeQualifier".into(), json!("MAIN_CARRIAGE"));
            let flt = client
                .create_logistics_object(airline_url, "TransportMovement", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            ctx.flight = Some(flt.clone());
            Ok(format!("[Airline] Created TransportMovement LH400 ({flt})"))
        }
        4 => {
            // Airline links ULD -> Flight LH400
            if let (Some(uld), Some(flt)) = (ctx.uld.clone(), ctx.flight.clone()) {
                patch_and_maybe_accept(
                    client,
                    &uld,
                    "Airline loads ULD onto Flight LH400",
                    &[StagedChange {
                        op: StagedOp::Add,
                        parent_iri: uld.clone(),
                        predicate_iri: format!("{CARGO_NS}loadedOn"),
                        label: "loadedOn".into(),
                        datatype_iri: format!("{XSD_NS}anyURI"),
                        old_value: String::new(),
                        new_value: flt.clone(),
                        embedded_class: None,
                    }],
                    auto_accept,
                )
                .await?;
                Ok(format!("[Airline] Loaded ULD onto Flight LH400 ({flt})"))
            } else {
                Ok("[Airline] Skipped ULD load".into())
            }
        }
        5 => {
            // Forwarder creates Piece #3 and adds it live to Waybill & Shipment!
            let mut f = Map::new();
            f.insert("cargo:goodsDescription".into(), json!("Express Medical Diagnostics #3"));
            let p3 = client
                .create_logistics_object(forwarder_url, "Piece", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            patch_and_maybe_accept(
                client,
                &ctx.shipment,
                "Forwarder adds Piece #3 live to Shipment",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.shipment.clone(),
                    predicate_iri: format!("{CARGO_NS}pieces"),
                    label: "pieces".into(),
                    datatype_iri: format!("{XSD_NS}anyURI"),
                    old_value: String::new(),
                    new_value: p3.clone(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            ctx.pieces.push(p3.clone());
            Ok(format!("[Forwarder] Added Piece #3 ({p3}) live to Shipment"))
        }
        6 => {
            // Airline posts RCS LogisticsEvent on Forwarder's Shipment
            client
                .create_logistics_event(
                    &ctx.shipment,
                    &CreateLogisticsEventInput {
                        is_status_update_event: false,
                        event_name: "Freight Received from Shipper".into(),
                        event_code: "RCS".into(),
                        event_date: Utc::now(),
                        event_time_type: "ACTUAL".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: None,
                        transport_movement_ref: None,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok("[Airline -> Forwarder] Posted LogisticsEvent RCS on Shipment".into())
        }
        7 => {
            // Forwarder creates Cargo 3.3.0 SecurityDeclaration & links to Shipment
            let mut f = Map::new();
            f.insert("cargo:securityStatus".into(), json!("SPX"));
            f.insert("cargo:issuedForShipment".into(), json!({ "@id": ctx.shipment }));
            let sec = client
                .create_logistics_object(forwarder_url, "SecurityDeclaration", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            patch_and_maybe_accept(
                client,
                &ctx.shipment,
                "Forwarder attaches Cargo 3.3.0 SecurityDeclaration",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.shipment.clone(),
                    predicate_iri: format!("{CARGO_NS}securityDeclarations"),
                    label: "securityDeclarations".into(),
                    datatype_iri: format!("{XSD_NS}anyURI"),
                    old_value: String::new(),
                    new_value: sec.clone(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            Ok(format!("[Forwarder] Attached SecurityDeclaration ({sec}) to Shipment"))
        }
        8 => {
            // Airline PATCHes Forwarder's Waybill with Cargo 3.3.0 agentReference
            patch_and_maybe_accept(
                client,
                &ctx.waybill,
                "Airline confirms booking & adds agentReference on Waybill",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.waybill.clone(),
                    predicate_iri: format!("{CARGO_NS}agentReference"),
                    label: "agentReference".into(),
                    datatype_iri: format!("{XSD_NS}string"),
                    old_value: String::new(),
                    new_value: "LH-CONFIRMED-FRA-JFK-2026".into(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            Ok("[Airline -> Forwarder] Updated Waybill agentReference".into())
        }
        9 => {
            // Airline posts Cargo 3.3.0 StatusUpdateEvent (BKD)
            client
                .create_logistics_event(
                    &ctx.shipment,
                    &CreateLogisticsEventInput {
                        is_status_update_event: true,
                        event_name: "Booked on Flight LH400".into(),
                        event_code: "BKD".into(),
                        event_date: Utc::now(),
                        event_time_type: "PLANNED".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: Some(ctx.pieces.len() as i64),
                        transport_movement_ref: Some("LH400".into()),
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok("[Airline -> Forwarder] Posted StatusUpdateEvent BKD (LH400)".into())
        }
        10 => {
            // Airline creates Piece #4 on Airline server and links it cross-server into Forwarder's Shipment!
            let mut f = Map::new();
            f.insert(
                "cargo:goodsDescription".into(),
                json!("Airline Dry-Ice Replenishment Pack #4"),
            );
            let p4 = client
                .create_logistics_object(airline_url, "Piece", Some(f))
                .await
                .map_err(|e| e.to_string())?;
            patch_and_maybe_accept(
                client,
                &ctx.shipment,
                "Airline adds cross-server Piece #4 to Forwarder Shipment",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.shipment.clone(),
                    predicate_iri: format!("{CARGO_NS}pieces"),
                    label: "pieces".into(),
                    datatype_iri: format!("{XSD_NS}anyURI"),
                    old_value: String::new(),
                    new_value: p4.clone(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            ctx.pieces.push(p4.clone());
            Ok(format!("[Airline -> Forwarder] Added cross-server Piece #4 ({p4}) to Shipment"))
        }
        11 => {
            // Forwarder grants AccessDelegation to Airline on Shipment & Waybill
            let loc = client
                .create_access_delegation(
                    forwarder_url,
                    &CreateAccessDelegationInput {
                        logistics_object_uris: vec![ctx.shipment.clone(), ctx.waybill.clone()],
                        is_requested_for_uri: ctx.airline_org.clone(),
                        permissions: vec![
                            "GET_LOGISTICS_OBJECT".into(),
                            "PATCH_LOGISTICS_OBJECT".into(),
                            "POST_LOGISTICS_EVENT".into(),
                        ],
                        description: Some("Delegate handling rights to Airline XYZ".into()),
                        notify_request_status_change: true,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("[Forwarder -> Airline] Created AccessDelegation ({loc})"))
        }
        12 => {
            // Airline subscribes to Forwarder's Shipment
            let loc = client
                .create_subscription(
                    forwarder_url,
                    &CreateSubscriptionInput {
                        subscriber_uri: airline_url.to_string(),
                        topic_type: "LOGISTICS_OBJECT_IDENTIFIER".into(),
                        topic: ctx.shipment.clone(),
                        description: Some("Airline live shipment watch".into()),
                        include_subscription_event_types: vec![
                            "LOGISTICS_OBJECT_UPDATED".into(),
                            "LOGISTICS_EVENT_RECEIVED".into(),
                        ],
                        send_logistics_object_body: true,
                        notify_request_status_change: true,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("[Airline -> Forwarder] Created Subscription ({loc})"))
        }
        13 => {
            // Airline posts API 2.3.0 Bulk Logistics Events across all Forwarder Pieces
            let fwd_pieces: Vec<String> = ctx
                .pieces
                .iter()
                .filter(|u| u.starts_with(forwarder_url))
                .cloned()
                .collect();
            let _ = client
                .create_bulk_logistics_events(
                    forwarder_url,
                    &fwd_pieces,
                    &CreateLogisticsEventInput {
                        is_status_update_event: true,
                        event_name: "Manifested on Flight LH400".into(),
                        event_code: "MAN".into(),
                        event_date: Utc::now(),
                        event_time_type: "ACTUAL".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: Some(fwd_pieces.len() as i64),
                        transport_movement_ref: Some("LH400".into()),
                    },
                )
                .await;
            Ok(format!(
                "[Airline -> Forwarder] Posted API 2.3.0 Bulk Event MAN across {} pieces",
                fwd_pieces.len()
            ))
        }
        14 => {
            // Forwarder updates Piece #1 temperature reading
            patch_and_maybe_accept(
                client,
                &ctx.piece_1,
                "IoT sensor update: 3.9°C stable",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.piece_1.clone(),
                    predicate_iri: format!("{CARGO_NS}goodsDescription"),
                    label: "goodsDescription".into(),
                    datatype_iri: format!("{XSD_NS}string"),
                    old_value: String::new(),
                    new_value: "Cold-Chain Pharma Pallet #1 (3.9°C — In-Flight Verified)".into(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            Ok("[Forwarder] Updated Piece #1 live temperature reading (3.9°C)".into())
        }
        15 => {
            // Airline posts DEP StatusUpdateEvent
            client
                .create_logistics_event(
                    &ctx.shipment,
                    &CreateLogisticsEventInput {
                        is_status_update_event: true,
                        event_name: "Departed Frankfurt (FRA)".into(),
                        event_code: "DEP".into(),
                        event_date: Utc::now(),
                        event_time_type: "ACTUAL".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: Some(ctx.pieces.len() as i64),
                        transport_movement_ref: Some("LH400".into()),
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok("[Airline -> Forwarder] Posted StatusUpdateEvent DEP (Departed FRA)".into())
        }
        16 => {
            // Airline submits VerificationRequest on Forwarder's Waybill
            let loc = client
                .create_verification_request(
                    forwarder_url,
                    &CreateVerificationInput {
                        logistics_object_uri: ctx.waybill.clone(),
                        revision: 1,
                        description: Some("Verify customs HS codes prior to JFK arrival".into()),
                        notify_request_status_change: true,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("[Airline -> Forwarder] Submitted VerificationRequest ({loc})"))
        }
        17 => {
            // Forwarder updates Shipment description with customs pre-clearance
            patch_and_maybe_accept(
                client,
                &ctx.shipment,
                "Forwarder adds US CBP pre-clearance note",
                &[StagedChange {
                    op: StagedOp::Add,
                    parent_iri: ctx.shipment.clone(),
                    predicate_iri: format!("{CARGO_NS}goodsDescription"),
                    label: "goodsDescription".into(),
                    datatype_iri: format!("{XSD_NS}string"),
                    old_value: String::new(),
                    new_value: "Temperature-Controlled Pharmaceuticals (FRA -> JFK · CBP Pre-Cleared)".into(),
                    embedded_class: None,
                }],
                auto_accept,
            )
            .await?;
            Ok("[Forwarder] Updated Shipment with CBP Pre-Cleared status".into())
        }
        18 => {
            // Airline posts ARR StatusUpdateEvent (Arrived JFK)
            client
                .create_logistics_event(
                    &ctx.shipment,
                    &CreateLogisticsEventInput {
                        is_status_update_event: true,
                        event_name: "Arrived New York (JFK)".into(),
                        event_code: "ARR".into(),
                        event_date: Utc::now(),
                        event_time_type: "ACTUAL".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: Some(ctx.pieces.len() as i64),
                        transport_movement_ref: Some("LH400".into()),
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok("[Airline -> Forwarder] Posted StatusUpdateEvent ARR (Arrived JFK)".into())
        }
        _ => {
            // Final step: Airline posts DLV StatusUpdateEvent (Delivered)
            client
                .create_logistics_event(
                    &ctx.shipment,
                    &CreateLogisticsEventInput {
                        is_status_update_event: true,
                        event_name: "Delivered to Consignee (JFK Cold Hub)".into(),
                        event_code: "DLV".into(),
                        event_date: Utc::now(),
                        event_time_type: "ACTUAL".into(),
                        recording_organization_uri: Some(ctx.airline_org.clone()),
                        recorded_piece_count: Some(ctx.pieces.len() as i64),
                        transport_movement_ref: Some("LH400".into()),
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok("[Airline -> Forwarder] Posted StatusUpdateEvent DLV (Delivered!)".into())
        }
    }
}

async fn run_reset(args: &CliArgs) -> Result<(), String> {
    let http = reqwest::Client::new();
    let try_mock = args.reset_mode == "mock" || args.reset_mode == "auto";
    let try_docker = args.reset_mode == "docker" || args.reset_mode == "auto";

    if try_mock {
        let mut mock_ok = true;
        for url in [&args.airline_url, &args.forwarder_url] {
            let res = http.post(format!("{url}/_admin/reset")).send().await;
            if !res.map(|r| r.status().is_success()).unwrap_or(false) {
                mock_ok = false;
            }
        }
        if mock_ok {
            println!(
                "Reset both local mock servers ({} & {}) cleanly.",
                args.airline_url, args.forwarder_url
            );
            return Ok(());
        }
    }

    if try_docker {
        println!("Resetting 2-server NE:ONE Docker Compose stack...");
        let compose_file = "tests/neone-docker/docker-compose.two-servers.yml";
        let down = Command::new("docker")
            .args(["compose", "-f", compose_file, "down", "-v"])
            .status()
            .map_err(|e| format!("Failed invoking docker compose: {e}"))?;
        if !down.success() {
            return Err("docker compose down -v failed".into());
        }
        let up = Command::new("docker")
            .args(["compose", "-f", compose_file, "up", "-d"])
            .status()
            .map_err(|e| format!("Failed invoking docker compose up: {e}"))?;
        if !up.success() {
            return Err("docker compose up -d failed".into());
        }
        println!("NE:ONE 2-server stack restarted fresh.");
        return Ok(());
    }

    Err("Could not reset servers (neither mock /_admin/reset nor docker compose succeeded)".into())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "neoneplay_scenario=info".into()),
        )
        .init();

    let args = match parse_cli() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}");
            print_usage();
            std::process::exit(1);
        }
    };

    match args.command.as_str() {
        "reset" => {
            if let Err(e) = run_reset(&args).await {
                eprintln!("Reset failed: {e}");
                std::process::exit(1);
            }
        }
        "seed" => {
            let client = make_client(&args.airline_url, &args.forwarder_url);
            if let Err(e) = seed_baseline(&client, &args.airline_url, &args.forwarder_url).await {
                eprintln!("Seed failed: {e}");
                std::process::exit(1);
            }
        }
        "start" => {
            let client = make_client(&args.airline_url, &args.forwarder_url);
            let mut ctx = match seed_baseline(&client, &args.airline_url, &args.forwarder_url).await
            {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Seed failed: {e}");
                    std::process::exit(1);
                }
            };

            const TOTAL_STEPS: usize = 20;
            let offsets = schedule_random_offsets(TOTAL_STEPS, args.duration, args.seed);
            println!(
                "Starting {TOTAL_STEPS} cross-server interactions over {:?} (random offsets)...\n",
                args.duration
            );

            let start_instant = tokio::time::Instant::now();
            for (idx, target_offset) in offsets.into_iter().enumerate() {
                let elapsed = start_instant.elapsed();
                if target_offset > elapsed {
                    tokio::time::sleep(target_offset - elapsed).await;
                }
                let at_secs = start_instant.elapsed().as_secs_f64();
                match execute_step(
                    idx,
                    &client,
                    &args.airline_url,
                    &args.forwarder_url,
                    args.auto_accept,
                    &mut ctx,
                )
                .await
                {
                    Ok(msg) => println!("[+{at_secs:6.2}s] ({:2}/{TOTAL_STEPS}) {msg}", idx + 1),
                    Err(err) => eprintln!("[+{at_secs:6.2}s] ({:2}/{TOTAL_STEPS}) WARN: {err}", idx + 1),
                }
            }
            println!(
                "\nScenario complete in {:.2}s! Run `neoneplay-scenario reset` to start fresh.",
                start_instant.elapsed().as_secs_f64()
            );
        }
        other => {
            eprintln!("Unknown command '{other}'");
            print_usage();
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_human_durations() {
        assert_eq!(parse_duration("2min").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_duration("45s").unwrap(), Duration::from_secs(45));
        assert_eq!(parse_duration("1m30s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_duration("10").unwrap(), Duration::from_secs(10));
    }

    #[test]
    fn schedules_20_sorted_offsets_within_duration() {
        let total = Duration::from_secs(120);
        let offsets = schedule_random_offsets(20, total, Some(42));
        assert_eq!(offsets.len(), 20);
        for w in offsets.windows(2) {
            assert!(w[0] <= w[1]);
        }
        assert!(*offsets.last().unwrap() <= total);
    }
}
