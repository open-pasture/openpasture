//! Clerk session exchange for mobile clients.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use op_core::people::{self, Accepted};
use op_core::users::{self, User};
use op_core::{ApiError, ApiJson, ApiResult, Ctx, Role};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
type RsaPublicKey = RsaPublicKeyComponents<Vec<u8>>;
use serde::{Deserialize, Serialize};

const CLOCK_LEEWAY_S: i64 = 10;
const JWKS_CACHE: Duration = Duration::from_secs(300);

pub fn router() -> Router<Ctx> {
    if !op_core::sim::hosted_mobile() {
        return Router::new();
    }
    Router::new().route("/api/auth/clerk", post(exchange)).route("/api/auth/bootstrap", post(bootstrap))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangeBody {
    token: String,
    name: Option<String>,
    email: Option<String>,
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapBody {
    secret: String,
    name: Option<String>,
    email: Option<String>,
    label: Option<String>,
}

#[derive(Serialize)]
struct ExchangeResponse {
    #[serde(flatten)]
    accepted: Accepted,
    farm_ready: bool,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

#[derive(Debug, Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    exp: i64,
    nbf: Option<i64>,
    iat: Option<i64>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kid: String,
    kty: String,
    n: String,
    e: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
}

struct CachedKeys {
    url: String,
    fetched: Instant,
    keys: HashMap<String, RsaPublicKey>,
}

fn cache() -> &'static Mutex<Option<CachedKeys>> {
    static CACHE: OnceLock<Mutex<Option<CachedKeys>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

async fn exchange(State(ctx): State<Ctx>, ApiJson(body): ApiJson<ExchangeBody>) -> ApiResult<Json<ExchangeResponse>> {
    let issuer = std::env::var("OP_CLERK_ISSUER").map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk sign-in is not configured."))?;
    let issuer = issuer.trim_end_matches('/');
    if !issuer.starts_with("https://") {
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk requires HTTPS."));
    }
    let jwks = std::env::var("OP_CLERK_JWKS_URL").unwrap_or_else(|_| format!("{issuer}/.well-known/jwks.json"));
    if !jwks.starts_with("https://") {
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk keys require HTTPS."));
    }
    let claims = verify(&body.token, issuer, &jwks).await?;
    finish(&ctx, issuer, &claims.sub, body.name.as_deref(), body.email.as_deref(), body.label.as_deref(), None).await
}

async fn bootstrap(State(ctx): State<Ctx>, ApiJson(body): ApiJson<BootstrapBody>) -> ApiResult<Json<ExchangeResponse>> {
    let expected = std::env::var("OP_BOOTSTRAP_SECRET").map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "Bootstrap sign-in is not configured."))?;
    if expected.trim().is_empty() || !constant_time_eq(body.secret.as_bytes(), expected.as_bytes()) {
        return Err(ApiError::unauthorized("Wrong bootstrap secret."));
    }
    finish(&ctx, "openpasture:bootstrap", "owner", body.name.as_deref(), body.email.as_deref(), body.label.as_deref(), Some(Role::Owner)).await
}

async fn finish(
    ctx: &Ctx,
    issuer: &str,
    subject: &str,
    name: Option<&str>,
    email: Option<&str>,
    label: Option<&str>,
    forced_role: Option<Role>,
) -> ApiResult<Json<ExchangeResponse>> {
    if subject.is_empty() || subject.len() > 255 {
        return Err(ApiError::unauthorized("The sign-in subject is invalid."));
    }
    let user = external_user(ctx, issuer, subject, name, email, forced_role).await?;
    let accepted = people::issue_token(ctx, user, label).await?;
    let farm_ready = ctx.store().get_farm().await?.is_some();
    Ok(Json(ExchangeResponse { accepted, farm_ready }))
}

async fn external_user(ctx: &Ctx, issuer: &str, subject: &str, name: Option<&str>, email: Option<&str>, forced_role: Option<Role>) -> ApiResult<User> {
    let display_name = name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Farmer");
    users::external_user(ctx, issuer, subject, display_name, email, forced_role.unwrap_or_else(configured_new_role)).await
}

fn configured_new_role() -> Role {
    match std::env::var("OP_CLERK_NEW_USER_ROLE").unwrap_or_else(|_| "manager".into()).to_ascii_lowercase().as_str() {
        "hand" => Role::Hand,
        "manager" => Role::Manager,
        _ => Role::Viewer,
    }
}

async fn verify(token: &str, issuer: &str, jwks_url: &str) -> ApiResult<Claims> {
    verify_at(token, issuer, jwks_url, chrono::Utc::now().timestamp()).await
}

async fn verify_at(token: &str, issuer: &str, jwks_url: &str, now: i64) -> ApiResult<Claims> {
    let mut parts = token.split('.');
    let (Some(h), Some(p), Some(s), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(ApiError::unauthorized("That Clerk session token is malformed."));
    };
    let header: Header = decode_json(h)?;
    if header.alg != "RS256" || header.kid.is_empty() {
        return Err(ApiError::unauthorized("That Clerk session token does not use RS256."));
    }
    let mut key = cached_key(jwks_url, &header.kid, false).await?;
    if key.is_none() {
        key = cached_key(jwks_url, &header.kid, true).await?;
    }
    let key = key.ok_or_else(|| ApiError::unauthorized("The Clerk signing key is unknown."))?;
    let sig_bytes = URL_SAFE_NO_PAD.decode(s).map_err(|_| ApiError::unauthorized("That Clerk session signature is malformed."))?;
    key.verify(&RSA_PKCS1_2048_8192_SHA256, format!("{h}.{p}").as_bytes(), &sig_bytes)
        .map_err(|_| ApiError::unauthorized("That Clerk session signature is invalid."))?;
    let claims: Claims = decode_json(p)?;
    if claims.iss.trim_end_matches('/') != issuer || claims.exp < now - CLOCK_LEEWAY_S || claims.nbf.is_some_and(|v| v > now + CLOCK_LEEWAY_S) {
        return Err(ApiError::unauthorized("That Clerk session token is expired or not for this server."));
    }
    if claims.iat.is_some_and(|v| v > now + CLOCK_LEEWAY_S) {
        return Err(ApiError::unauthorized("That Clerk session token is not valid yet."));
    }
    Ok(claims)
}

fn decode_json<T: for<'de> Deserialize<'de>>(part: &str) -> ApiResult<T> {
    let bytes = URL_SAFE_NO_PAD.decode(part).map_err(|_| ApiError::unauthorized("That Clerk session token is malformed."))?;
    serde_json::from_slice(&bytes).map_err(|_| ApiError::unauthorized("That Clerk session token is malformed."))
}

async fn cached_key(url: &str, kid: &str, force: bool) -> ApiResult<Option<RsaPublicKey>> {
    if !force {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = guard.as_ref().filter(|c| c.url == url && c.fetched.elapsed() < JWKS_CACHE) {
            return Ok(c.keys.get(kid).cloned());
        }
    }
    let set: Jwks = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Could not load Clerk keys."))?
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk signing keys are temporarily unavailable."))?
        .error_for_status()
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk signing keys are temporarily unavailable."))?
        .json()
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Clerk signing keys are invalid."))?;
    let mut keys = HashMap::new();
    for jwk in set.keys {
        if jwk.kty != "RSA" || jwk.alg.as_deref().is_some_and(|a| a != "RS256") || jwk.use_.as_deref().is_some_and(|u| u != "sig") {
            continue;
        }
        let Ok(n) = URL_SAFE_NO_PAD.decode(jwk.n) else { continue };
        let Ok(e) = URL_SAFE_NO_PAD.decode(jwk.e) else { continue };
        keys.insert(jwk.kid, RsaPublicKeyComponents { n, e });
    }
    let found = keys.get(kid).cloned();
    *cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedKeys { url: url.to_owned(), fetched: Instant::now(), keys });
    Ok(found)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |v, (x, y)| v | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn verifies_a_locally_signed_clerk_rs256_token() {
        // Fixed, offline RS256 test vector. Only the public key is retained.
        let jwks = json!({"keys": [{
            "kid":"local-test","kty":"RSA","alg":"RS256","use":"sig",
            "n":"9f42yBba-blUMc3t9JjHD-bWGQnadscE5T2tRLvREFOoawre8HwYSSX57QoBAIooQfb7hlgIhpH_J1P5SxmF0tDkQDa2cRVugBl_QgNVZKl5yRALemWAxttr2iHZzLBUsLNq1CEhsr8NsWDlJOJ01KCFQhAy7NLG6bIV-8-6-ntTYE6Sy5tkN0MQMpsQnQz-V0Wf4rfK5BsNRkbMzVIJTZPzRK_PmMM5_bjFTx84RUMFneU3Ozh3UAQa36IjLWPlIZuCg0zKW64VB0OZHvRk842RlFaTeuvWlPiBkEdHX04U54xM-RZeFxgQxm8s9QVrs-3FKU4f_Fe79K_DIX13Bw","e":"AQAB"
        }]});
        let app = Router::new().route("/jwks", axum::routing::get(move || async move { Json(jwks) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let token = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImxvY2FsLXRlc3QifQ.eyJpc3MiOiJodHRwczovL2NsZXJrLnRlc3QiLCJzdWIiOiJ1c2VyXzEyMyIsImlhdCI6MTAwMCwibmJmIjoxMDAwLCJleHAiOjEwNjB9.W6D60cIzO6M6UKPwEqMOTDQFaLFqh6bMdgHNJV7o26yXiENacKy7Z4cpXKosDAl_U2zL13nDO8QxPAQgs6Zj4H-Hwg_COX5AZXgqe43FEsyionb_4bBo_QXwHX9HBNtraQXcjkvNn0ZPr4-EQBCB-XV30-r14sgWxqixAC8Hxqq_x3BY686xDjv9NAxtDrBRPffTMjZzXPePnbWLkLkLbe1ennxXHU8yn7cadFNcC0y4iJObqoTQVlAJLEAroQ5Z5imi4Ha1lHWSj8JgmuxNCM9VMXRXvxwLugpupB8Bzb1qL2A4M0duCzGEqz_8RrH7dIveZ8FhoeNAotEnm7eJEQ";
        let url = format!("http://{addr}/jwks");
        let claims = verify_at(token, "https://clerk.test", &url, 1001).await.unwrap();
        assert_eq!(claims.sub, "user_123");
        for (issuer, at) in [("https://another.test", 1001), ("https://clerk.test", 1100), ("https://clerk.test", 950)] {
            assert_eq!(verify_at(token, issuer, &url, at).await.unwrap_err().status, StatusCode::UNAUTHORIZED);
        }
    }

    #[tokio::test]
    async fn signing_in_again_keeps_the_same_person_and_role() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Ctx::open(dir.path()).await.unwrap();
        let first = external_user(&ctx, "https://clerk.test", "one", None, None, Some(Role::Hand)).await.unwrap();
        let again = external_user(&ctx, "https://clerk.test", "one", None, None, Some(Role::Owner)).await.unwrap();
        assert_eq!(first.id, again.id);
        assert_eq!(again.role, Role::Hand);
    }
}
