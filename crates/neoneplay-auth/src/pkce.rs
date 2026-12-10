use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// PKCE S256 verifier/challenge + CSRF state pair for OAuth2/OIDC Authorization Code Flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl PkcePair {
    pub fn generate() -> Self {
        let mut verifier_bytes = [0u8; 32];
        let mut state_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut verifier_bytes);
        rand::thread_rng().fill_bytes(&mut state_bytes);

        let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
        let digest = Sha256::digest(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(digest);
        let state = URL_SAFE_NO_PAD.encode(state_bytes);

        Self {
            verifier,
            challenge,
            state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_sha256_of_verifier() {
        let pair = PkcePair::generate();
        assert!(pair.verifier.len() >= 43);
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(pair.verifier.as_bytes()));
        assert_eq!(pair.challenge, expected);
        assert!(!pair.state.is_empty());
    }
}
