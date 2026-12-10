pub mod jwt;
pub mod manager;
pub mod pkce;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub use jwt::JwtClaims;
pub use manager::{AuthCredentials, TokenManager, TokenState};
pub use pkce::PkcePair;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Invalid URL: {0}")]
    Url(#[from] url::ParseError),
    #[error("Token endpoint returned {status}: {body}")]
    TokenEndpoint { status: u16, body: String },
    #[error("Interactive login required for OIDC/SSO server '{0}'")]
    InteractiveLoginRequired(String),
    #[error("Shared auth profile '{0}' not found")]
    ProfileNotFound(Uuid),
    #[error("OIDC discovery failed: {0}")]
    Discovery(String),
    #[error("Loopback callback error: {0}")]
    Loopback(String),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Discovered metadata from `GET /` (`api:ServerInformation`) on a ONE Record 2.3.0 server.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveredServerInfo {
    pub data_holder_uri: Option<String>,
    pub supported_api_versions: Vec<String>,
    pub supported_ontologies: Vec<String>,
    pub supported_content_types: Vec<String>,
    pub last_checked: Option<DateTime<Utc>>,
}

/// Authentication strategy for a ONE Record server or reusable AuthProfile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthMethod {
    /// Open development server requiring no Authorization header.
    None,
    /// Manually pasted static Bearer token (with JWT expiry inspection).
    StaticBearer,
    /// OAuth2 Client Credentials flow (automatic proactive renewal).
    OAuth2ClientCredentials {
        token_url: String,
        client_id: String,
        #[serde(default)]
        scope: String,
        #[serde(default)]
        audience: Option<String>,
    },
    /// OIDC Authorization Code + PKCE flow via an OIDC broker (supports SAML 2.0 upstream brokering).
    OidcPkce {
        /// OIDC Issuer URL (used for `/.well-known/openid-configuration` discovery).
        issuer_url: String,
        /// Optional override if discovery is unavailable.
        #[serde(default)]
        authorization_url: Option<String>,
        #[serde(default)]
        token_url: Option<String>,
        client_id: String,
        #[serde(default = "default_oidc_scopes")]
        scopes: String,
        /// Optional broker IdP hint (e.g., Keycloak `kc_idp_hint` for SAML IdP).
        #[serde(default)]
        idp_hint: Option<String>,
        /// Optional redirect URI override (native defaults to `http://127.0.0.1:<port>/callback`).
        #[serde(default)]
        redirect_uri: Option<String>,
    },
    /// RFC 8693 OAuth 2.0 Token Exchange: trades an upstream OIDC/SSO profile token for a downstream bearer token.
    TokenExchange {
        token_url: String,
        client_id: String,
        /// Profile ID supplying the upstream subject token (e.g., corporate OIDC/SAML broker).
        upstream_profile_id: Uuid,
        #[serde(default)]
        audience: Option<String>,
        #[serde(default)]
        scope: String,
    },
    /// Inherit authentication from a reusable named AuthProfile.
    SharedProfile { profile_id: Uuid },
}

fn default_oidc_scopes() -> String {
    "openid profile email offline_access".to_string()
}

impl Default for AuthMethod {
    fn default() -> Self {
        Self::None
    }
}

/// Reusable named authentication profile (e.g. "Corporate Keycloak SAML Broker").
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthProfile {
    pub id: Uuid,
    pub name: String,
    pub method: AuthMethod,
}

/// A persisted ONE Record server connection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerConfig {
    pub id: Uuid,
    pub org_name: String,
    /// Full base URL including scheme (e.g., `https://neone.example.org` or `http://localhost:8080`).
    pub base_url: String,
    /// Hex accent color for the left stripe on `LOCard` nodes (e.g., `#DD7373`).
    pub color: String,
    #[serde(default)]
    pub auth_method: AuthMethod,
    /// Route requests through the configured CORS/auth proxy (defaults to `true`).
    #[serde(default = "default_true")]
    pub use_proxy: bool,
    /// Optional dev convenience: auto-accept `ChangeRequest`s submitted to this server.
    #[serde(default)]
    pub auto_accept_own_requests: bool,
    /// Last discovered `api:ServerInformation`.
    #[serde(default)]
    pub server_info: Option<DiscoveredServerInfo>,
}

fn default_true() -> bool {
    true
}

impl ServerConfig {
    pub fn new(
        org_name: impl Into<String>,
        base_url: impl Into<String>,
        color: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            org_name: org_name.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            color: color.into(),
            auth_method: AuthMethod::None,
            use_proxy: true,
            auto_accept_own_requests: false,
            server_info: None,
        }
    }

    /// Returns true if a given Logistics Object URI belongs to this server.
    pub fn matches_uri(&self, uri: &str) -> bool {
        let base = self.base_url.trim_end_matches('/');
        if base.is_empty() {
            return false;
        }
        uri.starts_with(base)
    }

    /// Normalized host string for display.
    pub fn display_host(&self) -> String {
        url::Url::parse(&self.base_url)
            .ok()
            .and_then(|u| {
                u.host_str().map(|h| match u.port() {
                    Some(p) => format!("{h}:{p}"),
                    None => h.to_string(),
                })
            })
            .unwrap_or_else(|| self.base_url.clone())
    }
}

/// Secret material stored separately from `config.json` (in OS Keyring on native or sessionStorage/localStorage on web).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretBundle {
    pub static_token: Option<String>,
    pub client_secret: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}
