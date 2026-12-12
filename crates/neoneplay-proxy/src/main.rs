use axum::{
    Router,
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

#[derive(Clone)]
struct ProxyState {
    http: reqwest::Client,
}

/// Forwarded ONE Record & OAuth2 headers to preserve across the proxy.
const FORWARD_REQ_HEADERS: &[&str] = &[
    "authorization",
    "accept",
    "content-type",
    "cache-control",
    "if-match",
    "if-none-match",
];

const FORWARD_RESP_HEADERS: &[&str] = &[
    "content-type",
    "location",
    "revision",
    "latest-revision",
    "type",
    "last-modified",
    "etag",
    "www-authenticate",
];

async fn proxy_handler(
    State(state): State<ProxyState>,
    method: Method,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Some(target_raw) = headers
        .get("x-target-url")
        .and_then(|v| v.to_str().ok())
        .or_else(|| query.get("url").map(String::as_str))
    else {
        return (
            StatusCode::BAD_REQUEST,
            "Missing target URL (provide X-Target-URL header or ?url=... query parameter)",
        )
            .into_response();
    };

    let Ok(target_url) = url::Url::parse(target_raw) else {
        return (StatusCode::BAD_REQUEST, "Invalid X-Target-URL").into_response();
    };
    if target_url.scheme() != "http" && target_url.scheme() != "https" {
        return (StatusCode::BAD_REQUEST, "Only http/https targets allowed").into_response();
    }

    let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let mut outbound = state.http.request(req_method, target_url);

    for name in FORWARD_REQ_HEADERS {
        if let Some(val) = headers.get(*name) {
            if let Ok(s) = val.to_str() {
                outbound = outbound.header(*name, s);
            }
        }
    }

    if !body.is_empty() {
        outbound = outbound.body(body);
    }

    match outbound.send().await {
        Ok(upstream) => {
            let status = StatusCode::from_u16(upstream.status().as_u16())
                .unwrap_or(StatusCode::BAD_GATEWAY);
            let mut resp_builder = Response::builder().status(status);
            for name in FORWARD_RESP_HEADERS {
                if let Some(val) = upstream.headers().get(*name) {
                    if let (Ok(hn), Ok(hv)) = (
                        HeaderName::from_bytes(name.as_bytes()),
                        HeaderValue::from_bytes(val.as_bytes()),
                    ) {
                        resp_builder = resp_builder.header(hn, hv);
                    }
                }
            }
            let bytes = upstream.bytes().await.unwrap_or_default();
            resp_builder
                .body(Body::from(bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            format!("Upstream proxy error: {e}"),
        )
            .into_response(),
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "neoneplay_proxy=info,tower_http=info".into()),
        )
        .init();

    let port: u16 = std::env::var("NEONEPLAY_PROXY_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8088);
    let web_dir = std::env::var("NEONEPLAY_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("crates/neoneplay-app/dist"));

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any)
        .expose_headers(Any);

    let state = ProxyState {
        http: reqwest::Client::new(),
    };

    let mut app = Router::new()
        .route("/proxy", any(proxy_handler))
        .with_state(state);

    if web_dir.exists() {
        tracing::info!("Serving WASM web bundle from {}", web_dir.display());
        app = app.fallback_service(ServeDir::new(web_dir));
    }

    let app = app
        .layer(cors)
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("cross-origin-embedder-policy"),
            HeaderValue::from_static("require-corp"),
        ));

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tracing::info!("NE:ONE Play proxy listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
