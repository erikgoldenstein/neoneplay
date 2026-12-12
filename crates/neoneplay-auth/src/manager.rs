use crate::{AuthError, AuthMethod, AuthProfile, JwtClaims, PkcePair, SecretBundle, ServerConfig};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use url::Url;
use uuid::Uuid;

/// Refresh tokens proactively when fewer than 60 seconds remain.
const REFRESH_MARGIN_SECS: i64 = 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenState {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl TokenState {
    pub fn is_valid(&self) -> bool {
        let Some(ref tok) = self.access_token else {
            return false;
        };
        if tok.is_empty() {
            return false;
        }
        if let Some(exp) = self.expires_at {
            return exp > Utc::now() + Duration::seconds(REFRESH_MARGIN_SECS);
        }
        if let Some(claims) = JwtClaims::decode_unverified(tok) {
            return !claims.is_expired_within(REFRESH_MARGIN_SECS);
        }
        true
    }

    pub fn claims(&self) -> Option<JwtClaims> {
        self.access_token
            .as_deref()
            .and_then(JwtClaims::decode_unverified)
    }
}

#[derive(Debug, Clone, Default)]
pub struct AuthCredentials {
    pub static_token: Option<String>,
    pub client_secret: Option<String>,
    pub token_state: TokenState,
}

impl From<SecretBundle> for AuthCredentials {
    fn from(b: SecretBundle) -> Self {
        Self {
            static_token: b.static_token,
            client_secret: b.client_secret,
            token_state: TokenState {
                access_token: b.access_token,
                refresh_token: b.refresh_token,
                id_token: b.id_token,
                expires_at: b.expires_at,
            },
        }
    }
}

impl From<&AuthCredentials> for SecretBundle {
    fn from(c: &AuthCredentials) -> Self {
        Self {
            static_token: c.static_token.clone(),
            client_secret: c.client_secret.clone(),
            access_token: c.token_state.access_token.clone(),
            refresh_token: c.token_state.refresh_token.clone(),
            id_token: c.token_state.id_token.clone(),
            expires_at: c.token_state.expires_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct OidcDiscoveryDoc {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

/// Manages server configs, shared auth profiles, secrets, and automatic token renewal.
#[derive(Clone)]
pub struct TokenManager {
    http: reqwest::Client,
    proxy_url: Arc<RwLock<Option<String>>>,
    servers: Arc<RwLock<HashMap<Uuid, ServerConfig>>>,
    profiles: Arc<RwLock<HashMap<Uuid, AuthProfile>>>,
    credentials: Arc<RwLock<HashMap<Uuid, AuthCredentials>>>,
}

impl Default for TokenManager {
    fn default() -> Self {
        Self::new(None)
    }
}

impl TokenManager {
    pub fn new(proxy_url: Option<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            proxy_url: Arc::new(RwLock::new(proxy_url)),
            servers: Arc::new(RwLock::new(HashMap::new())),
            profiles: Arc::new(RwLock::new(HashMap::new())),
            credentials: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn set_proxy_url(&self, proxy_url: Option<String>) {
        *self.proxy_url.write().unwrap() = proxy_url;
    }

    pub fn proxy_url(&self) -> Option<String> {
        self.proxy_url.read().unwrap().clone()
    }

    pub fn upsert_server(&self, server: ServerConfig) {
        self.servers.write().unwrap().insert(server.id, server);
    }

    pub fn remove_server(&self, server_id: Uuid) {
        self.servers.write().unwrap().remove(&server_id);
        self.credentials.write().unwrap().remove(&server_id);
    }

    pub fn list_servers(&self) -> Vec<ServerConfig> {
        self.servers.read().unwrap().values().cloned().collect()
    }

    pub fn find_server_for_uri(&self, uri: &str) -> Option<ServerConfig> {
        self.servers
            .read()
            .unwrap()
            .values()
            .find(|s| s.matches_uri(uri))
            .cloned()
    }

    pub fn upsert_profile(&self, profile: AuthProfile) {
        self.profiles.write().unwrap().insert(profile.id, profile);
    }

    pub fn remove_profile(&self, profile_id: Uuid) {
        self.profiles.write().unwrap().remove(&profile_id);
        self.credentials.write().unwrap().remove(&profile_id);
    }

    pub fn list_profiles(&self) -> Vec<AuthProfile> {
        self.profiles.read().unwrap().values().cloned().collect()
    }

    pub fn set_credentials(&self, owner_id: Uuid, creds: AuthCredentials) {
        self.credentials.write().unwrap().insert(owner_id, creds);
    }

    pub fn get_credentials(&self, owner_id: Uuid) -> AuthCredentials {
        self.credentials
            .read()
            .unwrap()
            .get(&owner_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Returns a valid bearer token for `server_id`, automatically renewing if expired/expiring.
    pub async fn get_valid_token_for_server(
        &self,
        server_id: Uuid,
    ) -> Result<Option<String>, AuthError> {
        let server = self.servers.read().unwrap().get(&server_id).cloned();
        let Some(server) = server else {
            return Ok(None);
        };
        self.resolve_token(server.id, &server.auth_method, server.use_proxy, false)
            .await
    }

    /// Force-refresh the token for `server_id` (e.g., after receiving HTTP 401).
    pub async fn force_refresh_for_server(
        &self,
        server_id: Uuid,
    ) -> Result<Option<String>, AuthError> {
        let server = self.servers.read().unwrap().get(&server_id).cloned();
        let Some(server) = server else {
            return Ok(None);
        };
        self.resolve_token(server.id, &server.auth_method, server.use_proxy, true)
            .await
    }

    async fn resolve_token(
        &self,
        owner_id: Uuid,
        method: &AuthMethod,
        use_proxy: bool,
        force_refresh: bool,
    ) -> Result<Option<String>, AuthError> {
        match method {
            AuthMethod::None => Ok(None),
            AuthMethod::StaticBearer => {
                let creds = self.get_credentials(owner_id);
                Ok(creds.static_token.filter(|t| !t.is_empty()))
            }
            AuthMethod::SharedProfile { profile_id } => {
                let profile = self
                    .profiles
                    .read()
                    .unwrap()
                    .get(profile_id)
                    .cloned()
                    .ok_or(AuthError::ProfileNotFound(*profile_id))?;
                Box::pin(self.resolve_token(
                    profile.id,
                    &profile.method,
                    use_proxy,
                    force_refresh,
                ))
                .await
            }
            AuthMethod::OAuth2ClientCredentials {
                token_url,
                client_id,
                scope,
                audience,
            } => {
                let creds = self.get_credentials(owner_id);
                if !force_refresh && creds.token_state.is_valid() {
                    return Ok(creds.token_state.access_token);
                }

                let mut form = vec![
                    ("grant_type", "client_credentials".to_string()),
                    ("client_id", client_id.clone()),
                ];
                if let Some(secret) = creds.client_secret.filter(|s| !s.is_empty()) {
                    form.push(("client_secret", secret));
                }
                if !scope.is_empty() {
                    form.push(("scope", scope.clone()));
                }
                if let Some(aud) = audience.as_ref().filter(|a| !a.is_empty()) {
                    form.push(("audience", aud.clone()));
                }

                let state = self.post_token_form(token_url, &form, use_proxy).await?;
                let tok = state.access_token.clone();
                self.update_token_state(owner_id, state);
                Ok(tok)
            }
            AuthMethod::OidcPkce {
                issuer_url,
                token_url,
                client_id,
                ..
            } => {
                let creds = self.get_credentials(owner_id);
                if !force_refresh && creds.token_state.is_valid() {
                    return Ok(creds.token_state.access_token);
                }

                // Attempt refresh_token grant automatically if we have one
                if let Some(refresh_token) = creds.token_state.refresh_token.clone() {
                    let resolved_token_url = match token_url.clone() {
                        Some(u) if !u.is_empty() => u,
                        _ => self.discover_oidc(issuer_url, use_proxy).await?.token_endpoint,
                    };
                    let form = vec![
                        ("grant_type", "refresh_token".to_string()),
                        ("client_id", client_id.clone()),
                        ("refresh_token", refresh_token),
                    ];
                    match self
                        .post_token_form(&resolved_token_url, &form, use_proxy)
                        .await
                    {
                        Ok(mut new_state) => {
                            if new_state.refresh_token.is_none() {
                                new_state.refresh_token = creds.token_state.refresh_token;
                            }
                            let tok = new_state.access_token.clone();
                            self.update_token_state(owner_id, new_state);
                            return Ok(tok);
                        }
                        Err(e) => {
                            tracing::warn!("OIDC refresh_token renewal failed: {e}");
                        }
                    }
                }

                Err(AuthError::InteractiveLoginRequired(owner_id.to_string()))
            }
            AuthMethod::TokenExchange {
                token_url,
                client_id,
                upstream_profile_id,
                audience,
                scope,
            } => {
                let creds = self.get_credentials(owner_id);
                if !force_refresh && creds.token_state.is_valid() {
                    return Ok(creds.token_state.access_token);
                }

                let upstream_profile = self
                    .profiles
                    .read()
                    .unwrap()
                    .get(upstream_profile_id)
                    .cloned()
                    .ok_or(AuthError::ProfileNotFound(*upstream_profile_id))?;

                let subject_token = Box::pin(self.resolve_token(
                    upstream_profile.id,
                    &upstream_profile.method,
                    use_proxy,
                    false,
                ))
                .await?
                .ok_or_else(|| {
                    AuthError::InteractiveLoginRequired(upstream_profile.name.clone())
                })?;

                let mut form = vec![
                    (
                        "grant_type",
                        "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
                    ),
                    ("client_id", client_id.clone()),
                    ("subject_token", subject_token),
                    (
                        "subject_token_type",
                        "urn:ietf:params:oauth:token-type:access_token".to_string(),
                    ),
                    (
                        "requested_token_type",
                        "urn:ietf:params:oauth:token-type:access_token".to_string(),
                    ),
                ];
                if let Some(secret) = creds.client_secret.filter(|s| !s.is_empty()) {
                    form.push(("client_secret", secret));
                }
                if let Some(aud) = audience.as_ref().filter(|a| !a.is_empty()) {
                    form.push(("audience", aud.clone()));
                }
                if !scope.is_empty() {
                    form.push(("scope", scope.clone()));
                }

                let state = self.post_token_form(token_url, &form, use_proxy).await?;
                let tok = state.access_token.clone();
                self.update_token_state(owner_id, state);
                Ok(tok)
            }
        }
    }

    pub async fn discover_oidc(
        &self,
        issuer_url: &str,
        use_proxy: bool,
    ) -> Result<OidcDiscoveryDoc, AuthError> {
        let well_known = format!(
            "{}/.well-known/openid-configuration",
            issuer_url.trim_end_matches('/')
        );
        let resp = self.send_get(&well_known, use_proxy).await?;
        if !resp.status().is_success() {
            return Err(AuthError::Discovery(format!(
                "HTTP {} from {well_known}",
                resp.status()
            )));
        }
        Ok(resp.json::<OidcDiscoveryDoc>().await?)
    }

    /// Build the OIDC Authorization Code + PKCE URL (including optional `kc_idp_hint` for SAML brokers).
    pub async fn build_oidc_authorize_url(
        &self,
        method: &AuthMethod,
        redirect_uri: &str,
        use_proxy: bool,
    ) -> Result<(Url, PkcePair, String), AuthError> {
        let AuthMethod::OidcPkce {
            issuer_url,
            authorization_url,
            token_url,
            client_id,
            scopes,
            idp_hint,
            ..
        } = method
        else {
            return Err(AuthError::Discovery(
                "AuthMethod is not OidcPkce".to_string(),
            ));
        };

        let (auth_ep, token_ep) = match (authorization_url.as_deref(), token_url.as_deref()) {
            (Some(a), Some(t)) if !a.is_empty() && !t.is_empty() => (a.to_string(), t.to_string()),
            _ => {
                let doc = self.discover_oidc(issuer_url, use_proxy).await?;
                (doc.authorization_endpoint, doc.token_endpoint)
            }
        };

        let pkce = PkcePair::generate();
        let mut url = Url::parse(&auth_ep)?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code");
            q.append_pair("client_id", client_id);
            q.append_pair("redirect_uri", redirect_uri);
            q.append_pair("scope", scopes);
            q.append_pair("state", &pkce.state);
            q.append_pair("code_challenge", &pkce.challenge);
            q.append_pair("code_challenge_method", "S256");
            if let Some(hint) = idp_hint.as_deref().filter(|h| !h.is_empty()) {
                q.append_pair("kc_idp_hint", hint);
            }
        }
        Ok((url, pkce, token_ep))
    }

    /// Exchange an OIDC authorization code + PKCE verifier for tokens and store them under `owner_id`.
    pub async fn exchange_oidc_code(
        &self,
        owner_id: Uuid,
        token_url: &str,
        client_id: &str,
        code: &str,
        redirect_uri: &str,
        pkce_verifier: &str,
        use_proxy: bool,
    ) -> Result<TokenState, AuthError> {
        let form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.to_string()),
            ("code", code.to_string()),
            ("redirect_uri", redirect_uri.to_string()),
            ("code_verifier", pkce_verifier.to_string()),
        ];
        let state = self.post_token_form(token_url, &form, use_proxy).await?;
        self.update_token_state(owner_id, state.clone());
        Ok(state)
    }

    /// Native desktop interactive OIDC/SAML-brokered SSO login using an ephemeral loopback HTTP listener.
    #[cfg(not(target_family = "wasm"))]
    pub async fn interactive_oidc_login_native(
        &self,
        owner_id: Uuid,
        method: &AuthMethod,
        use_proxy: bool,
    ) -> Result<TokenState, AuthError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let AuthMethod::OidcPkce { client_id, .. } = method else {
            return Err(AuthError::Loopback("Method is not OidcPkce".into()));
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| AuthError::Loopback(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| AuthError::Loopback(e.to_string()))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");

        let (auth_url, pkce, token_ep) = self
            .build_oidc_authorize_url(method, &redirect_uri, use_proxy)
            .await?;

        open::that(auth_url.as_str()).map_err(|e| AuthError::Loopback(e.to_string()))?;

        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| AuthError::Loopback(e.to_string()))?;
        let mut buf = [0u8; 4096];
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|e| AuthError::Loopback(e.to_string()))?;
        let req_str = String::from_utf8_lossy(&buf[..n]);
        let path = req_str
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| AuthError::Loopback("Malformed HTTP callback request".into()))?;

        let callback_url = Url::parse(&format!("http://127.0.0.1:{port}{path}"))?;
        let mut code = None;
        let mut state = None;
        let mut err_desc = None;
        for (k, v) in callback_url.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error_description" | "error" => err_desc = Some(v.into_owned()),
                _ => {}
            }
        }

        let html = if code.is_some() && state.as_deref() == Some(pkce.state.as_str()) {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body style='font-family:sans-serif;text-align:center;padding:48px'><h2>NE:ONE Play Login Successful</h2><p>You may close this tab and return to NE:ONE Play.</p></body></html>"
        } else {
            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html\r\n\r\n<html><body style='font-family:sans-serif;text-align:center;padding:48px'><h2>Login Failed</h2><p>Invalid state or missing authorization code.</p></body></html>"
        };
        let _ = stream.write_all(html.as_bytes()).await;
        let _ = stream.shutdown().await;

        if let Some(err) = err_desc {
            return Err(AuthError::Loopback(err));
        }
        if state.as_deref() != Some(pkce.state.as_str()) {
            return Err(AuthError::Loopback("CSRF state mismatch".into()));
        }
        let code = code.ok_or_else(|| AuthError::Loopback("Missing code parameter".into()))?;

        self.exchange_oidc_code(
            owner_id,
            &token_ep,
            client_id,
            &code,
            &redirect_uri,
            &pkce.verifier,
            use_proxy,
        )
        .await
    }

    fn update_token_state(&self, owner_id: Uuid, state: TokenState) {
        let mut guard = self.credentials.write().unwrap();
        let entry = guard.entry(owner_id).or_default();
        entry.token_state = state;
    }

    fn build_proxy_url(proxy_base: &str, target_url: &str) -> String {
        let base = format!("{}/proxy", proxy_base.trim_end_matches('/'));
        if let Ok(mut parsed) = Url::parse(&base) {
            parsed.query_pairs_mut().append_pair("url", target_url);
            parsed.to_string()
        } else {
            base
        }
    }

    async fn send_get(&self, target_url: &str, use_proxy: bool) -> Result<reqwest::Response, AuthError> {
        let proxy = if use_proxy {
            self.proxy_url.read().unwrap().clone()
        } else {
            None
        };
        if let Some(proxy_base) = proxy {
            let proxy_ep = Self::build_proxy_url(&proxy_base, target_url);
            Ok(self
                .http
                .get(proxy_ep)
                .header("X-Target-URL", target_url)
                .send()
                .await?)
        } else {
            Ok(self.http.get(target_url).send().await?)
        }
    }

    async fn post_token_form(
        &self,
        token_url: &str,
        form: &[(&str, String)],
        use_proxy: bool,
    ) -> Result<TokenState, AuthError> {
        let proxy = if use_proxy {
            self.proxy_url.read().unwrap().clone()
        } else {
            None
        };
        let req = if let Some(proxy_base) = proxy {
            let proxy_ep = Self::build_proxy_url(&proxy_base, token_url);
            self.http
                .post(proxy_ep)
                .header("X-Target-URL", token_url)
                .form(form)
        } else {
            self.http.post(token_url).form(form)
        };

        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AuthError::TokenEndpoint {
                status: status.as_u16(),
                body,
            });
        }

        let parsed: OAuthTokenResponse = resp.json().await?;
        let expires_at = parsed
            .expires_in
            .map(|secs| Utc::now() + Duration::seconds(secs))
            .or_else(|| JwtClaims::decode_unverified(&parsed.access_token).and_then(|c| c.expires_at()));

        Ok(TokenState {
            access_token: Some(parsed.access_token),
            refresh_token: parsed.refresh_token,
            id_token: parsed.id_token,
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn client_credentials_acquires_and_caches_token() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=client_credentials"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "tok-123",
                "expires_in": 3600
            })))
            .expect(1)
            .mount(&mock)
            .await;

        let mgr = TokenManager::new(None);
        let mut srv = ServerConfig::new("Airline", "https://airline.test", "#DD7373");
        srv.use_proxy = false;
        srv.auth_method = AuthMethod::OAuth2ClientCredentials {
            token_url: format!("{}/token", mock.uri()),
            client_id: "neone-client".into(),
            scope: "one-record".into(),
            audience: None,
        };
        let id = srv.id;
        mgr.upsert_server(srv);
        mgr.set_credentials(
            id,
            AuthCredentials {
                client_secret: Some("super-secret".into()),
                ..Default::default()
            },
        );

        let t1 = mgr.get_valid_token_for_server(id).await.unwrap();
        let t2 = mgr.get_valid_token_for_server(id).await.unwrap();
        assert_eq!(t1.as_deref(), Some("tok-123"));
        assert_eq!(t2.as_deref(), Some("tok-123"));
    }

    #[tokio::test]
    async fn oidc_refresh_token_auto_renews_when_expiring() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=refresh_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "fresh-access-tok",
                "refresh_token": "rotated-refresh-tok",
                "expires_in": 3600
            })))
            .expect(1)
            .mount(&mock)
            .await;

        let mgr = TokenManager::new(None);
        let mut srv = ServerConfig::new("Brokered SAML", "https://sso.test", "#51A3A3");
        srv.use_proxy = false;
        srv.auth_method = AuthMethod::OidcPkce {
            issuer_url: mock.uri(),
            authorization_url: Some(format!("{}/auth", mock.uri())),
            token_url: Some(format!("{}/token", mock.uri())),
            client_id: "neoneplay".into(),
            scopes: "openid offline_access".into(),
            idp_hint: Some("corp-saml".into()),
            redirect_uri: None,
        };
        let id = srv.id;
        mgr.upsert_server(srv);
        mgr.set_credentials(
            id,
            AuthCredentials {
                token_state: TokenState {
                    access_token: Some("expired-tok".into()),
                    refresh_token: Some("old-refresh".into()),
                    id_token: None,
                    expires_at: Some(Utc::now() - Duration::seconds(10)),
                },
                ..Default::default()
            },
        );

        let tok = mgr.get_valid_token_for_server(id).await.unwrap();
        assert_eq!(tok.as_deref(), Some("fresh-access-tok"));
        assert_eq!(
            mgr.get_credentials(id).token_state.refresh_token.as_deref(),
            Some("rotated-refresh-tok")
        );
    }

    #[tokio::test]
    async fn token_exchange_trades_upstream_profile_for_downstream_token() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/downstream/token"))
            .and(body_string_contains("token-exchange"))
            .and(body_string_contains("subject_token=upstream-sso-jwt"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "downstream-1r-jwt",
                "expires_in": 1800
            })))
            .expect(1)
            .mount(&mock)
            .await;

        let mgr = TokenManager::new(None);
        let upstream = AuthProfile {
            id: Uuid::new_v4(),
            name: "Corp OIDC Broker".into(),
            method: AuthMethod::StaticBearer,
        };
        mgr.upsert_profile(upstream.clone());
        mgr.set_credentials(
            upstream.id,
            AuthCredentials {
                static_token: Some("upstream-sso-jwt".into()),
                ..Default::default()
            },
        );

        let mut srv = ServerConfig::new("Downstream Airline", "https://downstream.test", "#EAD94C");
        srv.use_proxy = false;
        srv.auth_method = AuthMethod::TokenExchange {
            token_url: format!("{}/downstream/token", mock.uri()),
            client_id: "neoneplay".into(),
            upstream_profile_id: upstream.id,
            audience: Some("neone-api".into()),
            scope: "one-record".into(),
        };
        let id = srv.id;
        mgr.upsert_server(srv);

        let tok = mgr.get_valid_token_for_server(id).await.unwrap();
        assert_eq!(tok.as_deref(), Some("downstream-1r-jwt"));
    }
}
