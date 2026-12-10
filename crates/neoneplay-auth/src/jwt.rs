use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Decoded (unverified) JWT payload claims for UI inspection and proactive expiry checks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct JwtClaims {
    pub sub: Option<String>,
    pub iss: Option<String>,
    pub exp: Option<i64>,
    pub iat: Option<i64>,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
    /// NE:ONE / ONE Record standard claim identifying the acting Logistics Agent URI.
    pub logistics_agent_uri: Option<String>,
}

impl JwtClaims {
    /// Decode the payload segment of a compact JWS (`header.payload.signature`).
    pub fn decode_unverified(token: &str) -> Option<Self> {
        let mut parts = token.split('.');
        let _header = parts.next()?;
        let payload_b64 = parts.next()?;
        let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.exp.and_then(|ts| DateTime::from_timestamp(ts, 0))
    }

    pub fn is_expired_within(&self, margin_secs: i64) -> bool {
        let Some(exp) = self.expires_at() else {
            return false;
        };
        exp <= Utc::now() + chrono::Duration::seconds(margin_secs)
    }

    pub fn seconds_remaining(&self) -> Option<i64> {
        self.expires_at()
            .map(|exp| (exp - Utc::now()).num_seconds())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_neone_jwt_claims() {
        let payload = serde_json::json!({
            "sub": "user-123",
            "iss": "https://keycloak.example.org/realms/neone",
            "exp": 4_102_444_800i64,
            "logistics_agent_uri": "https://airline.example.org/logistics-objects/org-1"
        });
        let b64 = URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        let fake_jwt = format!("eyJhbGciOiJSUzI1NiJ9.{b64}.sig");
        let claims = JwtClaims::decode_unverified(&fake_jwt).unwrap();
        assert_eq!(claims.sub.as_deref(), Some("user-123"));
        assert_eq!(
            claims.logistics_agent_uri.as_deref(),
            Some("https://airline.example.org/logistics-objects/org-1")
        );
        assert!(!claims.is_expired_within(60));
    }
}
