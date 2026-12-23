//! The server's Ed25519 key pair, for signing boundaries. Lives in the data
//! directory as `server_ed25519.key` (base64 secret, 0600).

use std::path::Path;

use anyhow::Context;
use op_protocol::{SigningKey, decode_signing_key, encode_signing_key, generate_signing_key};

pub const KEY_FILE: &str = "server_ed25519.key";

pub fn load_or_create(data_dir: &Path) -> anyhow::Result<SigningKey> {
    let path = data_dir.join(KEY_FILE);
    if path.exists() {
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        return decode_signing_key(&text).map_err(|_| anyhow::anyhow!("{} is not a valid key", path.display()));
    }
    let key = generate_signing_key();
    crate::secrets::write_private(&path, encode_signing_key(&key).as_bytes())?;
    tracing::info!("generated server signing key");
    Ok(key)
}

/// sha256 hex of a collar key, as stored in `collars.key_hash`.
pub fn hash_key(key: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh random collar key (hex, 32 bytes).
pub fn new_collar_key() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The token in an `Authorization: Bearer <token>` header (RFC 9110 §11.1:
/// scheme is case-insensitive, ASCII space or tab separates it from the token).
/// Returns `None` when the scheme is not `Bearer` or the token is empty.
pub fn parse_bearer(header: &str) -> Option<&str> {
    let trimmed = header.trim();
    let (scheme, rest) = trimmed.split_once([' ', '\t'])?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    (!token.is_empty()).then_some(token)
}

/// The Bearer token from HTTP request headers. Every inbound route and
/// middleware reads `Authorization` through this helper so auth, rate limits
/// and wire logging always agree on the credential.
pub fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok().and_then(parse_bearer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bearer_handles_case_and_whitespace() {
        assert_eq!(parse_bearer("Bearer abc"), Some("abc"));
        assert_eq!(parse_bearer("bearer abc"), Some("abc"));
        assert_eq!(parse_bearer("BEARER abc"), Some("abc"));
        assert_eq!(parse_bearer("Bearer  abc  "), Some("abc"));
        assert_eq!(parse_bearer("  Bearer\tabc\t"), Some("abc"));
        assert_eq!(parse_bearer("Bearer "), None);
        assert_eq!(parse_bearer("Bearer   "), None);
        assert_eq!(parse_bearer("Bearer"), None);
        assert_eq!(parse_bearer("Basic dXNlcjpwYXNz"), None);
        assert_eq!(parse_bearer("rawkey"), None);
        assert_eq!(parse_bearer(""), None);
    }

    #[test]
    fn bearer_token_reads_authorization_header() {
        let mut headers = axum::http::HeaderMap::new();
        assert_eq!(bearer_token(&headers), None);
        headers.insert(axum::http::header::AUTHORIZATION, "bEaReR  tok_123 ".parse().unwrap());
        assert_eq!(bearer_token(&headers), Some("tok_123"));
    }
}
