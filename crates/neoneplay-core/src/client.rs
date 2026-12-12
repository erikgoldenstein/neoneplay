use crate::jsonld::{extract_type_iri, resolve_graph_recursive, short_type_name};
use crate::models::*;
use chrono::Utc;
use neoneplay_auth::{AuthError, DiscoveredServerInfo, TokenManager};
use neoneplay_ontology::{API_NS, CARGO_NS, CODE_LISTS_NS};
use reqwest::{Method, Response, StatusCode};
use serde_json::{Map, Value, json};
use thiserror::Error;
use url::Url;

pub const LD_JSON: &str = "application/ld+json";

fn build_proxy_url(proxy_base: &str, target_url: &str) -> String {
    let base = format!("{}/proxy", proxy_base.trim_end_matches('/'));
    if let Ok(mut parsed) = Url::parse(&base) {
        parsed.query_pairs_mut().append_pair("url", target_url);
        parsed.to_string()
    } else {
        base
    }
}

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Auth error: {0}")]
    Auth(#[from] AuthError),
    #[error("Invalid URL: {0}")]
    Url(#[from] url::ParseError),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ONE Record API error ({}): {}", .0.status_code, .0.title)]
    Api(OneRecordApiError),
    #[error("Missing Location header in 201 response")]
    MissingLocationHeader,
}

#[derive(Clone)]
pub struct OneRecordClient {
    http: reqwest::Client,
    tokens: TokenManager,
}

impl OneRecordClient {
    pub fn new(tokens: TokenManager) -> Self {
        Self {
            http: reqwest::Client::new(),
            tokens,
        }
    }

    pub fn token_manager(&self) -> &TokenManager {
        &self.tokens
    }

    /// Execute a ONE Record HTTP request with automatic server matching, proxy routing,
    /// bearer token injection, and 401 force-refresh retry.
    async fn send_request(
        &self,
        method: Method,
        target_url: &str,
        body: Option<&Value>,
    ) -> Result<Response, ClientError> {
        let server = self.tokens.find_server_for_uri(target_url);
        let use_proxy = server.as_ref().map(|s| s.use_proxy).unwrap_or(true);
        let token = match &server {
            Some(s) => self.tokens.get_valid_token_for_server(s.id).await?,
            None => None,
        };

        let resp = self
            .send_once(method.clone(), target_url, body, token.as_deref(), use_proxy)
            .await?;

        if resp.status() == StatusCode::UNAUTHORIZED {
            if let Some(s) = &server {
                if let Ok(Some(fresh_tok)) = self.tokens.force_refresh_for_server(s.id).await {
                    return self
                        .send_once(method, target_url, body, Some(&fresh_tok), use_proxy)
                        .await;
                }
            }
        }

        Ok(resp)
    }

    async fn send_once(
        &self,
        method: Method,
        target_url: &str,
        body: Option<&Value>,
        token: Option<&str>,
        use_proxy: bool,
    ) -> Result<Response, ClientError> {
        let proxy = if use_proxy {
            self.tokens.proxy_url()
        } else {
            None
        };

        let mut req = if let Some(proxy_base) = proxy {
            let proxy_ep = build_proxy_url(&proxy_base, target_url);
            self.http
                .request(method, proxy_ep)
                .header("X-Target-URL", target_url)
        } else {
            self.http.request(method, target_url)
        };

        req = req
            .header("Accept", LD_JSON)
            .header("Cache-Control", "no-cache");

        if let Some(tok) = token {
            req = req.header("Authorization", format!("Bearer {tok}"));
        }

        if let Some(b) = body {
            req = req
                .header("Content-Type", LD_JSON)
                .body(serde_json::to_string(b)?);
        }

        Ok(req.send().await?)
    }

    async fn check_error(resp: Response) -> Result<Response, ClientError> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let code = status.as_u16();
        let text = resp.text().await.unwrap_or_default();
        let parsed = serde_json::from_str::<Value>(&text).ok();
        let err = parse_one_record_error(code, parsed, &text);
        Err(ClientError::Api(err))
    }

    /// `GET /` — Discover ONE Record 2.3.0 `api:ServerInformation`.
    pub async fn discover_server_info(
        &self,
        base_url: &str,
    ) -> Result<DiscoveredServerInfo, ClientError> {
        let url = format!("{}/", base_url.trim_end_matches('/'));
        let resp = Self::check_error(self.send_request(Method::GET, &url, None).await?).await?;
        let raw: Value = resp.json().await?;
        let resolved = resolve_graph_recursive(&raw, &url);

        let data_holder_uri = get_id_or_str(&resolved, "hasDataHolder");
        let supported_api_versions = get_string_list(&resolved, "hasSupportedApiVersion");
        let supported_ontologies = get_string_list(&resolved, "hasSupportedOntology");
        let supported_content_types = get_string_list(&resolved, "hasSupportedContentType");

        Ok(DiscoveredServerInfo {
            data_holder_uri,
            supported_api_versions,
            supported_ontologies,
            supported_content_types,
            last_checked: Some(Utc::now()),
        })
    }

    /// `POST /logistics-objects` — Create a new Logistics Object, returning its `Location` URI.
    pub async fn create_logistics_object(
        &self,
        base_url: &str,
        class_local_name: &str,
        extra_fields: Option<Map<String, Value>>,
    ) -> Result<String, ClientError> {
        let url = format!("{}/logistics-objects", base_url.trim_end_matches('/'));
        let mut obj = Map::new();
        obj.insert(
            "@context".to_string(),
            json!({ "cargo": CARGO_NS, "api": API_NS }),
        );
        obj.insert("@type".to_string(), json!(format!("cargo:{class_local_name}")));
        if let Some(fields) = extra_fields {
            for (k, v) in fields {
                obj.insert(k, v);
            }
        }
        let payload = Value::Object(obj);
        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }

    /// `GET {uri}` — Fetch a Logistics Object (optionally `?embedded=true` and/or `?at=<ISO8601>`).
    pub async fn get_logistics_object(
        &self,
        uri: &str,
        embedded: bool,
        at: Option<&str>,
    ) -> Result<LogisticsObjectResponse, ClientError> {
        let mut url = Url::parse(uri)?;
        {
            let mut q = url.query_pairs_mut();
            if embedded {
                q.append_pair("embedded", "true");
            }
            if let Some(ts) = at {
                q.append_pair("at", ts);
            }
        }
        let resp =
            Self::check_error(self.send_request(Method::GET, url.as_str(), None).await?).await?;

        let revision = header_u64(&resp, "revision");
        let latest_revision = header_u64(&resp, "latest-revision").or(revision);
        let header_type = header_str(&resp, "type");
        let last_modified = header_str(&resp, "last-modified");

        let raw_body: Value = resp.json().await?;
        let body = resolve_graph_recursive(&raw_body, uri);
        let type_iri = header_type.or_else(|| extract_type_iri(&body));

        Ok(LogisticsObjectResponse {
            uri: uri.to_string(),
            type_iri,
            revision,
            latest_revision,
            last_modified,
            body,
            raw_body,
        })
    }

    /// `HEAD {uri}` — Lightweight metadata & latest revision check.
    pub async fn head_logistics_object(&self, uri: &str) -> Result<LogisticsObjectHead, ClientError> {
        let resp = Self::check_error(self.send_request(Method::HEAD, uri, None).await?).await?;
        let revision = header_u64(&resp, "revision");
        let latest_revision = header_u64(&resp, "latest-revision").or(revision);
        Ok(LogisticsObjectHead {
            uri: uri.to_string(),
            type_iri: header_str(&resp, "type"),
            revision,
            latest_revision,
            last_modified: header_str(&resp, "last-modified"),
        })
    }

    /// `PATCH {uri}` — Submit an `api:Change` request; returns the `Location` URI of the created `ChangeRequest`.
    pub async fn patch_logistics_object(
        &self,
        uri: &str,
        change_payload: &Value,
    ) -> Result<String, ClientError> {
        let resp = Self::check_error(
            self.send_request(Method::PATCH, uri, Some(change_payload))
                .await?,
        )
        .await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }

    /// `GET {uri}/audit-trail` — Retrieve the Audit Trail of a Logistics Object.
    pub async fn get_audit_trail(
        &self,
        uri: &str,
        updated_from: Option<&str>,
        updated_to: Option<&str>,
        status: Option<RequestStatus>,
    ) -> Result<AuditTrail, ClientError> {
        let trail_url = format!("{}/audit-trail", uri.trim_end_matches('/'));
        let mut url = Url::parse(&trail_url)?;
        {
            let mut q = url.query_pairs_mut();
            if let Some(f) = updated_from {
                q.append_pair("updatedFrom", f);
            }
            if let Some(t) = updated_to {
                q.append_pair("updatedTo", t);
            }
            if let Some(s) = status {
                q.append_pair("status", s.as_query_param());
            }
        }
        let resp =
            Self::check_error(self.send_request(Method::GET, url.as_str(), None).await?).await?;
        let raw: Value = resp.json().await?;
        let resolved = resolve_graph_recursive(&raw, &trail_url);

        let latest_revision = get_nested_value(&resolved, "hasLatestRevision")
            .and_then(|s| s.parse::<u64>().ok());

        let mut requests = Vec::new();
        for key in ["hasChangeRequest", "hasActionRequest"] {
            if let Some(val) = find_prop(&resolved, key) {
                match val {
                    Value::Array(arr) => {
                        for item in arr {
                            requests.push(parse_action_request(item, Some(uri)));
                        }
                    }
                    Value::Object(_) => {
                        requests.push(parse_action_request(val, Some(uri)));
                    }
                    _ => {}
                }
            }
        }

        Ok(AuditTrail {
            uri: resolved
                .get("@id")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            latest_revision,
            action_requests: requests,
            raw,
        })
    }

    /// `GET {uri}/logistics-events` — List Logistics Events (including Cargo 3.3.0 `StatusUpdateEvent`).
    pub async fn get_logistics_events(
        &self,
        uri: &str,
    ) -> Result<Vec<LogisticsEventRecord>, ClientError> {
        let url = format!("{}/logistics-events", uri.trim_end_matches('/'));
        let resp = Self::check_error(self.send_request(Method::GET, &url, None).await?).await?;
        let raw: Value = resp.json().await?;

        let items: Vec<Value> = if let Some(graph) = raw.get("@graph").and_then(Value::as_array) {
            graph
                .iter()
                .filter(|n| {
                    extract_type_iri(n)
                        .map(|t| t.contains("Event"))
                        .unwrap_or(false)
                })
                .map(|n| {
                    if let Some(id) = n.get("@id").and_then(Value::as_str) {
                        resolve_graph_recursive(&raw, id)
                    } else {
                        n.clone()
                    }
                })
                .collect()
        } else if raw.is_object() && raw.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
            vec![raw]
        } else {
            Vec::new()
        };

        let mut events: Vec<_> = items.into_iter().map(parse_logistics_event).collect();
        events.sort_by(|a, b| b.event_date.cmp(&a.event_date));
        Ok(events)
    }

    /// `POST {uri}/logistics-events` — Create a `LogisticsEvent` or Cargo 3.3.0 `StatusUpdateEvent`.
    pub async fn create_logistics_event(
        &self,
        lo_uri: &str,
        input: &CreateLogisticsEventInput,
    ) -> Result<String, ClientError> {
        let url = format!("{}/logistics-events", lo_uri.trim_end_matches('/'));
        let payload = build_logistics_event_jsonld(lo_uri, input);
        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }

    /// `POST {base_url}/logistics-events` — ONE Record API 2.3.0 Bulk Logistics Events creation!
    pub async fn create_bulk_logistics_events(
        &self,
        base_url: &str,
        lo_uris: &[String],
        input: &CreateLogisticsEventInput,
    ) -> Result<Value, ClientError> {
        let url = format!("{}/logistics-events", base_url.trim_end_matches('/'));
        let graph_items: Vec<Value> = lo_uris
            .iter()
            .map(|lo_uri| build_logistics_event_jsonld(lo_uri, input))
            .collect();
        let payload = json!({
            "@context": {
                "cargo": CARGO_NS,
                "codes": CODE_LISTS_NS
            },
            "@graph": graph_items
        });
        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let text = resp.text().await.unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or_else(|_| json!({ "status": "created" })))
    }

    /// `GET {action_request_uri}` — Retrieve an ActionRequest.
    pub async fn get_action_request(
        &self,
        action_request_uri: &str,
    ) -> Result<ActionRequestSummary, ClientError> {
        let resp =
            Self::check_error(self.send_request(Method::GET, action_request_uri, None).await?)
                .await?;
        let raw: Value = resp.json().await?;
        let resolved = resolve_graph_recursive(&raw, action_request_uri);
        Ok(parse_action_request(&resolved, None))
    }

    /// `PATCH {action_request_uri}?status=REQUEST_ACCEPTED|REQUEST_REJECTED`
    pub async fn update_action_request_status(
        &self,
        action_request_uri: &str,
        status: RequestStatus,
    ) -> Result<(), ClientError> {
        let mut url = Url::parse(action_request_uri)?;
        url.query_pairs_mut()
            .append_pair("status", status.as_query_param());
        Self::check_error(
            self.send_request(Method::PATCH, url.as_str(), None).await?,
        )
        .await?;
        Ok(())
    }

    /// `DELETE {action_request_uri}` — Revoke an ActionRequest.
    pub async fn revoke_action_request(&self, action_request_uri: &str) -> Result<(), ClientError> {
        Self::check_error(
            self.send_request(Method::DELETE, action_request_uri, None)
                .await?,
        )
        .await?;
        Ok(())
    }

    /// `POST {base_url}/subscriptions` — Create a ONE Record 2.3.0 Subscription request.
    pub async fn create_subscription(
        &self,
        base_url: &str,
        input: &CreateSubscriptionInput,
    ) -> Result<String, ClientError> {
        let url = format!("{}/subscriptions", base_url.trim_end_matches('/'));
        let event_types: Vec<Value> = input
            .include_subscription_event_types
            .iter()
            .map(|t| json!({ "@id": format!("{API_NS}{t}") }))
            .collect();
        let mut payload = json!({
            "@context": { "api": API_NS },
            "@type": "api:Subscription",
            "api:hasSubscriber": { "@id": input.subscriber_uri },
            "api:hasTopicType": { "@id": format!("{API_NS}{}", input.topic_type) },
            "api:hasTopic": {
                "@type": "http://www.w3.org/2001/XMLSchema#anyURI",
                "@value": input.topic
            },
            "api:sendLogisticsObjectBody": {
                "@type": "http://www.w3.org/2001/XMLSchema#boolean",
                "@value": input.send_logistics_object_body.to_string()
            },
            "api:notifyRequestStatusChange": {
                "@type": "http://www.w3.org/2001/XMLSchema#boolean",
                "@value": input.notify_request_status_change.to_string()
            }
        });
        if !event_types.is_empty() {
            payload["api:includeSubscriptionEventType"] = Value::Array(event_types);
        }
        if let Some(desc) = &input.description {
            payload["api:hasDescription"] = json!(desc);
        }

        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }

    /// `GET {base_url}/subscriptions?topicType=...&topic=...`
    pub async fn get_subscriptions(
        &self,
        base_url: &str,
        topic_type: &str,
        topic: &str,
    ) -> Result<Value, ClientError> {
        let sub_url = format!("{}/subscriptions", base_url.trim_end_matches('/'));
        let mut url = Url::parse(&sub_url)?;
        url.query_pairs_mut()
            .append_pair("topicType", topic_type)
            .append_pair("topic", topic);
        let resp =
            Self::check_error(self.send_request(Method::GET, url.as_str(), None).await?).await?;
        Ok(resp.json().await?)
    }

    /// `POST {base_url}/access-delegations` — Create a ONE Record 2.3.0 Access Delegation request.
    pub async fn create_access_delegation(
        &self,
        base_url: &str,
        input: &CreateAccessDelegationInput,
    ) -> Result<String, ClientError> {
        let url = format!("{}/access-delegations", base_url.trim_end_matches('/'));
        let los: Vec<Value> = input
            .logistics_object_uris
            .iter()
            .map(|u| json!({ "@id": u }))
            .collect();
        let perms: Vec<Value> = input
            .permissions
            .iter()
            .map(|p| json!({ "@id": format!("{API_NS}{p}") }))
            .collect();
        let mut payload = json!({
            "@context": { "api": API_NS },
            "@type": "api:AccessDelegation",
            "api:hasLogisticsObject": los,
            "api:isRequestedFor": { "@id": input.is_requested_for_uri },
            "api:hasPermission": perms,
            "api:notifyRequestStatusChange": {
                "@type": "http://www.w3.org/2001/XMLSchema#boolean",
                "@value": input.notify_request_status_change.to_string()
            }
        });
        if let Some(desc) = &input.description {
            payload["api:hasDescription"] = json!(desc);
        }
        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }

    /// `POST {base_url}/verification-requests` — Create a ONE Record 2.3.0 Verification Request.
    pub async fn create_verification_request(
        &self,
        base_url: &str,
        input: &CreateVerificationInput,
    ) -> Result<String, ClientError> {
        let url = format!("{}/verification-requests", base_url.trim_end_matches('/'));
        let mut payload = json!({
            "@context": { "api": API_NS },
            "@type": "api:Verification",
            "api:hasLogisticsObject": { "@id": input.logistics_object_uri },
            "api:hasRevision": {
                "@type": "http://www.w3.org/2001/XMLSchema#positiveInteger",
                "@value": input.revision.to_string()
            },
            "api:notifyRequestStatusChange": {
                "@type": "http://www.w3.org/2001/XMLSchema#boolean",
                "@value": input.notify_request_status_change.to_string()
            }
        });
        if let Some(desc) = &input.description {
            payload["api:hasDescription"] = json!(desc);
        }
        let resp =
            Self::check_error(self.send_request(Method::POST, &url, Some(&payload)).await?).await?;
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .ok_or(ClientError::MissingLocationHeader)?;
        Ok(location)
    }
}

fn build_logistics_event_jsonld(lo_uri: &str, input: &CreateLogisticsEventInput) -> Value {
    let now_iso = Utc::now().to_rfc3339();
    let event_date_iso = input.event_date.to_rfc3339();
    let event_type = if input.is_status_update_event {
        "cargo:StatusUpdateEvent"
    } else {
        "cargo:LogisticsEvent"
    };

    let code_value = if input.event_code.starts_with("http://")
        || input.event_code.starts_with("https://")
    {
        json!({ "@id": input.event_code })
    } else {
        json!({
            "@type": "cargo:CodeListElement",
            "cargo:code": input.event_code
        })
    };

    let time_type_value = if input.event_time_type.starts_with("http://")
        || input.event_time_type.starts_with("https://")
    {
        json!({ "@id": input.event_time_type })
    } else {
        json!({ "@id": format!("{CARGO_NS}{}", input.event_time_type) })
    };

    let mut obj = json!({
        "@context": {
            "cargo": CARGO_NS,
            "codes": CODE_LISTS_NS
        },
        "@type": event_type,
        "cargo:creationDate": {
            "@type": "http://www.w3.org/2001/XMLSchema#dateTime",
            "@value": now_iso
        },
        "cargo:eventDate": {
            "@type": "http://www.w3.org/2001/XMLSchema#dateTime",
            "@value": event_date_iso
        },
        "cargo:eventName": input.event_name,
        "cargo:eventCode": code_value,
        "cargo:eventTimeType": time_type_value,
        "cargo:eventFor": { "@id": lo_uri }
    });

    if let Some(org_uri) = input
        .recording_organization_uri
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        obj["cargo:recordingOrganization"] = json!({ "@id": org_uri });
    }

    if input.is_status_update_event {
        if let Some(count) = input.recorded_piece_count {
            obj["cargo:recordedPieceCount"] = json!({
                "@type": "http://www.w3.org/2001/XMLSchema#integer",
                "@value": count.to_string()
            });
        }
        if let Some(ref tm) = input.transport_movement_ref {
            if !tm.is_empty() {
                obj["cargo:transportMovementReference"] = json!(tm);
            }
        }
    }

    obj
}

fn header_str(resp: &Response, name: &str) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
}

fn header_u64(resp: &Response, name: &str) -> Option<u64> {
    header_str(resp, name).and_then(|s| s.parse::<u64>().ok())
}

fn find_prop<'a>(obj: &'a Value, local: &str) -> Option<&'a Value> {
    let map = obj.as_object()?;
    map.get(local)
        .or_else(|| map.get(&format!("api:{local}")))
        .or_else(|| map.get(&format!("cargo:{local}")))
        .or_else(|| map.get(&format!("{API_NS}{local}")))
        .or_else(|| map.get(&format!("{CARGO_NS}{local}")))
}

fn get_nested_value(obj: &Value, local: &str) -> Option<String> {
    let v = find_prop(obj, local)?;
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Object(m) => m
            .get("@value")
            .and_then(|val| match val {
                Value::String(s) => Some(s.clone()),
                other => Some(other.to_string()),
            })
            .or_else(|| m.get("@id").and_then(Value::as_str).map(ToString::to_string))
            .or_else(|| get_nested_value(v, "code")),
        _ => None,
    }
}

fn get_id_or_str(obj: &Value, local: &str) -> Option<String> {
    let v = find_prop(obj, local)?;
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(m) => m.get("@id").and_then(Value::as_str).map(ToString::to_string),
        _ => None,
    }
}

fn get_string_list(obj: &Value, local: &str) -> Vec<String> {
    let Some(v) = find_prop(obj, local) else {
        return Vec::new();
    };
    match v {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => Some(s.clone()),
                Value::Object(m) => m
                    .get("@value")
                    .or_else(|| m.get("@id"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                _ => None,
            })
            .collect(),
        Value::String(s) => vec![s.clone()],
        Value::Object(m) => m
            .get("@value")
            .or_else(|| m.get("@id"))
            .and_then(Value::as_str)
            .map(|s| vec![s.to_string()])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn parse_logistics_event(raw: Value) -> LogisticsEventRecord {
    let event_type = extract_type_iri(&raw)
        .map(|t| short_type_name(&t))
        .unwrap_or_else(|| "LogisticsEvent".to_string());
    LogisticsEventRecord {
        uri: raw.get("@id").and_then(Value::as_str).map(ToString::to_string),
        event_type,
        event_name: get_nested_value(&raw, "eventName"),
        event_code: get_nested_value(&raw, "eventCode").map(|s| short_type_name(&s)),
        event_date: get_nested_value(&raw, "eventDate"),
        creation_date: get_nested_value(&raw, "creationDate"),
        event_time_type: get_nested_value(&raw, "eventTimeType").map(|s| short_type_name(&s)),
        recording_organization: get_id_or_str(&raw, "recordingOrganization")
            .or_else(|| get_id_or_str(&raw, "recordedBy")),
        event_for: get_id_or_str(&raw, "eventFor").or_else(|| get_id_or_str(&raw, "linkedObject")),
        recorded_piece_count: get_nested_value(&raw, "recordedPieceCount")
            .and_then(|s| s.parse::<i64>().ok()),
        recorded_weight: get_nested_value(&raw, "recordedWeight"),
        recorded_volume: get_nested_value(&raw, "recordedVolume"),
        raw,
    }
}

fn parse_action_request(raw: &Value, fallback_lo: Option<&str>) -> ActionRequestSummary {
    let uri = raw
        .get("@id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let request_type = extract_type_iri(raw)
        .map(|t| short_type_name(&t))
        .unwrap_or_else(|| "ActionRequest".to_string());
    let status = get_nested_value(raw, "hasRequestStatus")
        .map(|s| RequestStatus::from_iri_or_str(&s))
        .unwrap_or(RequestStatus::RequestPending);
    let requested_at = get_nested_value(raw, "isRequestedAt");
    let requested_by = get_id_or_str(raw, "isRequestedBy");

    let change_node = find_prop(raw, "hasChange");
    let revision = change_node
        .and_then(|c| get_nested_value(c, "hasRevision"))
        .or_else(|| get_nested_value(raw, "hasRevision"))
        .and_then(|s| s.parse::<u64>().ok());
    let description = change_node
        .and_then(|c| get_nested_value(c, "hasDescription"))
        .or_else(|| get_nested_value(raw, "hasDescription"));
    let target_lo_uri = change_node
        .and_then(|c| get_id_or_str(c, "hasLogisticsObject"))
        .or_else(|| get_id_or_str(raw, "hasLogisticsObject"))
        .or_else(|| fallback_lo.map(ToString::to_string));

    ActionRequestSummary {
        uri,
        request_type,
        status,
        requested_at,
        requested_by,
        revision,
        description,
        target_lo_uri,
        raw: raw.clone(),
    }
}

fn parse_one_record_error(status_code: u16, parsed: Option<Value>, fallback: &str) -> OneRecordApiError {
    if let Some(val) = parsed {
        let title = get_nested_value(&val, "hasTitle")
            .unwrap_or_else(|| format!("HTTP {status_code}"));
        let mut details = Vec::new();
        if let Some(det) = find_prop(&val, "hasErrorDetail") {
            let list = match det {
                Value::Array(a) => a.clone(),
                other => vec![other.clone()],
            };
            for d in list {
                let code = get_nested_value(&d, "hasCode").unwrap_or_default();
                let msg = get_nested_value(&d, "hasMessage").unwrap_or_default();
                if !code.is_empty() || !msg.is_empty() {
                    details.push(format!("{code}: {msg}").trim_matches(':').trim().to_string());
                }
            }
        }
        return OneRecordApiError {
            status_code,
            title,
            details,
            raw: Some(val),
        };
    }

    OneRecordApiError {
        status_code,
        title: if fallback.is_empty() {
            format!("HTTP {status_code}")
        } else {
            fallback.chars().take(200).collect()
        },
        details: Vec::new(),
        raw: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neoneplay_auth::{AuthCredentials, AuthMethod, ServerConfig};
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn full_one_record_2_3_0_contract_flow() {
        let mock = MockServer::start().await;

        // 1. Server Information (GET /)
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "@id": format!("{}/", mock.uri()),
                "@type": "https://onerecord.iata.org/ns/api#ServerInformation",
                "https://onerecord.iata.org/ns/api#hasDataHolder": { "@id": "https://airline.test/org" },
                "https://onerecord.iata.org/ns/api#hasSupportedApiVersion": ["2.3.0"],
                "https://onerecord.iata.org/ns/api#hasSupportedOntology": ["https://onerecord.iata.org/ns/cargo/3.3.0"]
            })))
            .mount(&mock)
            .await;

        // 2. Create LO (POST /logistics-objects)
        let lo_uri = format!("{}/logistics-objects/ship-1", mock.uri());
        Mock::given(method("POST"))
            .and(path("/logistics-objects"))
            .respond_with(
                ResponseTemplate::new(201).insert_header("Location", lo_uri.as_str()),
            )
            .mount(&mock)
            .await;

        // 3. Get LO (GET /logistics-objects/ship-1)
        Mock::given(method("GET"))
            .and(path("/logistics-objects/ship-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Revision", "2")
                    .insert_header("Latest-Revision", "2")
                    .insert_header("Type", "https://onerecord.iata.org/ns/cargo#Shipment")
                    .set_body_json(json!({
                        "@id": lo_uri,
                        "@type": "https://onerecord.iata.org/ns/cargo#Shipment",
                        "https://onerecord.iata.org/ns/cargo#goodsDescription": "Pharma"
                    })),
            )
            .mount(&mock)
            .await;

        // 4. Bulk Logistics Events (POST /logistics-events)
        Mock::given(method("POST"))
            .and(path("/logistics-events"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "created": 2 })))
            .mount(&mock)
            .await;

        // 5. ActionRequest accept (PATCH /action-requests/ar-1?status=REQUEST_ACCEPTED)
        Mock::given(method("PATCH"))
            .and(path("/action-requests/ar-1"))
            .and(query_param("status", "REQUEST_ACCEPTED"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&mock)
            .await;

        let tm = TokenManager::new(None);
        let mut srv = ServerConfig::new("Local NE:ONE", mock.uri(), "#51A3A3");
        srv.use_proxy = false;
        tm.upsert_server(srv);

        let client = OneRecordClient::new(tm);

        let info = client.discover_server_info(&mock.uri()).await.unwrap();
        assert_eq!(info.supported_api_versions, vec!["2.3.0"]);

        let created_uri = client
            .create_logistics_object(&mock.uri(), "Shipment", None)
            .await
            .unwrap();
        assert_eq!(created_uri, lo_uri);

        let lo = client
            .get_logistics_object(&created_uri, false, None)
            .await
            .unwrap();
        assert_eq!(lo.revision, Some(2));
        assert_eq!(
            lo.type_iri.as_deref(),
            Some("https://onerecord.iata.org/ns/cargo#Shipment")
        );

        let event_input = CreateLogisticsEventInput {
            is_status_update_event: true,
            event_name: "Departed".into(),
            event_code: "DEP".into(),
            event_date: Utc::now(),
            event_time_type: "ACTUAL".into(),
            recording_organization_uri: None,
            recorded_piece_count: Some(5),
            transport_movement_ref: Some("LH400".into()),
        };
        let bulk_res = client
            .create_bulk_logistics_events(
                &mock.uri(),
                &[lo_uri.clone(), format!("{}/logistics-objects/ship-2", mock.uri())],
                &event_input,
            )
            .await
            .unwrap();
        assert_eq!(bulk_res["created"], 2);

        client
            .update_action_request_status(
                &format!("{}/action-requests/ar-1", mock.uri()),
                RequestStatus::RequestAccepted,
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn retries_on_401_after_forcing_token_refresh() {
        let mock = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "renewed-tok",
                "expires_in": 3600
            })))
            .mount(&mock)
            .await;

        Mock::given(method("GET"))
            .and(path("/logistics-objects/p1"))
            .and(header("Authorization", "Bearer stale-tok"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&mock)
            .await;

        Mock::given(method("GET"))
            .and(path("/logistics-objects/p1"))
            .and(header("Authorization", "Bearer renewed-tok"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "@id": format!("{}/logistics-objects/p1", mock.uri()),
                "@type": "https://onerecord.iata.org/ns/cargo#Piece"
            })))
            .mount(&mock)
            .await;

        let tm = TokenManager::new(None);
        let mut srv = ServerConfig::new("Secured NE:ONE", mock.uri(), "#DD7373");
        srv.use_proxy = false;
        srv.auth_method = AuthMethod::OAuth2ClientCredentials {
            token_url: format!("{}/token", mock.uri()),
            client_id: "cid".into(),
            scope: "".into(),
            audience: None,
        };
        let sid = srv.id;
        tm.upsert_server(srv);
        tm.set_credentials(
            sid,
            AuthCredentials {
                client_secret: Some("sec".into()),
                token_state: neoneplay_auth::TokenState {
                    access_token: Some("stale-tok".into()),
                    expires_at: Some(Utc::now() + chrono::Duration::hours(1)),
                    ..Default::default()
                },
                ..Default::default()
            },
        );

        let client = OneRecordClient::new(tm);
        let lo = client
            .get_logistics_object(&format!("{}/logistics-objects/p1", mock.uri()), false, None)
            .await
            .unwrap();
        assert_eq!(
            lo.type_iri.as_deref(),
            Some("https://onerecord.iata.org/ns/cargo#Piece")
        );
    }
}
