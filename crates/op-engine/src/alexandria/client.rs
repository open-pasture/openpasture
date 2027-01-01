//! Firecrawl's Alexandria over HTTP: one `POST /v2/scrape` runs up to
//! [`BATCH`] calls, each a provider, one of its capabilities and that
//! capability's options. Each call answers or fails by itself.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Calls sent in one request.
pub const BATCH: usize = 10;
const ATTEMPTS: u32 = 3;

/// Where Alexandria is. Tests point this at a server of their own; so does
/// Firecrawl's own variable, for whoever runs their own Firecrawl.
#[derive(Debug, Clone)]
pub struct Service {
    pub url: String,
    pub timeout: Duration,
    /// Wait before the first retry; three times that before the second.
    pub retry: Duration,
}

pub const URL_ENV: &str = "FIRECRAWL_API_URL";
const URL: &str = "https://api.firecrawl.dev";

impl Default for Service {
    fn default() -> Self {
        let url = std::env::var(URL_ENV).ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| URL.into());
        Self { url: url.trim().trim_end_matches('/').to_owned(), timeout: Duration::from_secs(150), retry: Duration::from_secs(2) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub provider: String,
    pub capability: String,
    pub options: Value,
}

impl Call {
    pub fn new(provider: &str, capability: &str, options: Value) -> Self {
        Self { provider: provider.into(), capability: capability.into(), options }
    }

    /// It asks many sources itself and may take a minute of the two a request
    /// has: it goes alone.
    fn is_long(&self) -> bool {
        self.is_history() && self.options.get("layers").is_some()
    }

    fn is_history(&self) -> bool {
        (self.provider.as_str(), self.capability.as_str()) == ("firecrawl", "place/history")
    }

    /// An answer that doesn't say what was asked isn't one, and mustn't replace
    /// the last one that did: a list of what there is, without a list.
    fn checked(&self, r: Reply) -> Reply {
        let bare = |v: &Value| v["available_layers"].as_array().is_none_or(Vec::is_empty);
        if self.is_history() && !self.is_long() && r.answer.as_ref().is_ok_and(bare) {
            return Reply { answer: Err(Failure::new("bad_answer", "Alexandria didn't say which records it has here.")), ..r };
        }
        r
    }
}

/// The calls of each request, by their place in `calls`.
pub fn requests(calls: &[Call]) -> Vec<Vec<usize>> {
    let (long, short): (Vec<usize>, Vec<usize>) = (0..calls.len()).partition(|i| calls[*i].is_long());
    short.chunks(BATCH).map(<[usize]>::to_vec).chain(long.into_iter().map(|i| vec![i])).collect()
}

/// Why a call has no answer. `code` is Alexandria's, or one of ours: `no_key`,
/// `daily_limit`, `busy`, `unreachable` (it was never sent), `no_reply`,
/// `bad_answer`, `unfinished` (it answered, and none of its sources did).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub code: String,
    pub message: String,
    /// Where a person settles it: a provider's terms to read and accept. Never opened by this server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), url: None }
    }

    /// The source looked and has nothing for this ground or question: asking
    /// again soon gets the same.
    pub fn is_settled(&self) -> bool {
        let c = self.code.to_lowercase();
        ["outside_coverage", "not_found", "invalid_input", "no_data"].contains(&c.as_str())
    }

    /// Alexandria no longer has the tool, or takes the question another way. It
    /// says nothing about the ground, and only a change at either end mends it.
    pub fn is_changed(&self) -> bool {
        ["unknown_provider", "unknown_capability", "invalid_option"].contains(&self.code.to_lowercase().as_str())
    }

    /// It was sent and nobody said what became of it: it may have run, and been charged.
    pub fn may_have_cost(&self) -> bool {
        ["no_reply", "request_unresolved", "request_in_flight"].contains(&self.code.as_str())
    }
}

/// What became of a call.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// What it cost; `None` when nobody can say yet.
    pub credits: Option<i64>,
    pub answer: Result<Value, Failure>,
}

impl Reply {
    fn failed(f: Failure) -> Self {
        Self { credits: (!f.may_have_cost()).then_some(0), answer: Err(f) }
    }
}

/// Run up to [`BATCH`] calls, answers in the order asked. `id` names the
/// request: sent again after a lost connection it is answered, not charged, twice.
pub async fn send(s: &Service, key: &str, id: &str, calls: &[Call]) -> Vec<Reply> {
    match request(s, key, id, calls).await {
        Ok(items) => calls.iter().enumerate().map(|(i, c)| c.checked(items.get(i).map_or_else(no_answer, one))).collect(),
        // A call the server refuses outright takes the others in its request with it.
        Err((status, _)) if calls.len() > 1 && matches!(status, 400 | 403 | 404) => {
            let mut out = Vec::with_capacity(calls.len());
            for (i, call) in calls.iter().enumerate() {
                out.push(match request(s, key, &format!("{id}-{i}"), std::slice::from_ref(call)).await {
                    Ok(items) => call.checked(items.first().map_or_else(no_answer, one)),
                    Err((_, f)) => Reply::failed(f),
                });
            }
            out
        }
        Err((_, f)) => calls.iter().map(|_| Reply::failed(f.clone())).collect(),
    }
}

fn no_answer() -> Reply {
    Reply::failed(Failure::new("bad_answer", "Alexandria answered without a result for this call."))
}

fn one(item: &Value) -> Reply {
    if let Some(e) = item.get("error").filter(|e| !e.is_null()) {
        return Reply::failed(failure(e, item));
    }
    let Some(data) = item.get("data").filter(|d| !d.is_null()) else { return no_answer() };
    // A tool that asks others is free itself: what they cost is in its answer, and may not be all in yet.
    let cost = item["creditsCost"].as_i64().unwrap_or(0).max(data["providerCredits"].as_i64().unwrap_or(0)).max(0);
    Reply { credits: (data["billingComplete"] != false).then_some(cost), answer: unfinished(data).map_or_else(|| Ok(data.clone()), Err) }
}

/// Why an answer in layers isn't one: every layer failed or was left out, which
/// says nothing about the place.
fn unfinished(data: &Value) -> Option<Failure> {
    let layers = data["layers"].as_object().filter(|l| !l.is_empty())?;
    if !layers.values().all(|l| matches!(l["status"].as_str(), Some("error" | "skipped"))) {
        return None;
    }
    let skipped = layers.values().all(|l| l["status"] == "skipped");
    let why = if skipped { "It wasn't looked up: the lookup reached its cost or time limit." } else { "The source didn't answer." };
    let note = layers.values().find_map(|l| l["note"].as_str()).map(str::trim).filter(|n| !n.is_empty()).unwrap_or(why);
    Some(Failure::new("unfinished", note.chars().take(500).collect::<String>()))
}

/// An error in either of its places: a call's `{ error: { code, message } }`,
/// or the whole request's `{ code, error: "message", requiresAction }`.
fn failure(e: &Value, around: &Value) -> Failure {
    let text = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let url = [&e["requiresAction"]["url"], &around["requiresAction"]["url"], &e["details"]["requiresAction"]["url"]].into_iter().find_map(text);
    Failure {
        code: text(&e["code"]).or_else(|| text(&around["code"])).unwrap_or_else(|| "error".into()),
        message: text(&e["message"]).or_else(|| text(e)).unwrap_or_else(|| "The call failed.".into()).chars().take(500).collect(),
        url: url.filter(|u| u.starts_with("https://")),
    }
}

/// The results, or the HTTP status (0: none) and why.
async fn request(s: &Service, key: &str, id: &str, calls: &[Call]) -> Result<Vec<Value>, (u16, Failure)> {
    let unreachable = |m: String| (0, Failure::new("unreachable", m));
    let http = op_core::net::client_builder().timeout(s.timeout).build().map_err(|e| unreachable(e.to_string()))?;
    let url = op_core::net::guarded(&format!("{}/v2/scrape", s.url)).await.map_err(unreachable)?;
    let body = json!({ "alexandria": calls });
    let mut attempt = 1;
    loop {
        let sent = http.post(url.clone()).bearer_auth(key).header("x-request-id", id).json(&body).send().await;
        let (status, why) = match sent {
            Ok(r) => {
                let status = r.status().as_u16();
                match r.json::<Value>().await {
                    Ok(v) if (200..300).contains(&status) && v["success"] != false => {
                        let items = &v["data"]["alexandria"];
                        return Ok(items.as_array().cloned().unwrap_or_else(|| vec![items.clone()]));
                    }
                    Ok(v) => (status, named(status, failure(&v["error"], &v))),
                    // Without the URL reqwest adds: nothing in it helps.
                    Err(e) => (status, named(status, Failure::new("bad_answer", format!("Alexandria answered {status}: {}", e.without_url())))),
                }
            }
            Err(e) => {
                let code = if e.is_connect() { "unreachable" } else { "no_reply" };
                (0, Failure::new(code, format!("Couldn't reach Alexandria: {}", e.without_url())))
            }
        };
        // The same id again: still running (409), not known yet (503), or lost on the way.
        if attempt >= ATTEMPTS || !matches!(status, 0 | 409 | 500..=599) {
            return Err((status, why));
        }
        tokio::time::sleep(s.retry * 3u32.pow(attempt - 1)).await;
        attempt += 1;
    }
}

/// The refusals a farmer can do something about, in words that say what.
fn named(status: u16, f: Failure) -> Failure {
    let (code, message) = match status {
        401 => ("bad_key", "Firecrawl doesn't accept the key. Check it in Settings, Land data."),
        402 => ("no_credits", "The Firecrawl account is out of credits."),
        429 => ("rate_limited", "Firecrawl is getting too many requests from this account. It is tried again later."),
        403 if f.url.is_some() => return Failure { message: "This source has terms someone on the Firecrawl account must accept first.".into(), ..f },
        _ => return f,
    };
    Failure { code: code.into(), message: message.into(), url: f.url }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_read_where_ever_they_are() {
        let item = json!({ "provider": "x", "capability": "y", "error": { "code": "outside_coverage", "message": "Not in the US." } });
        let f = one(&item).answer.unwrap_err();
        assert_eq!((f.code.as_str(), f.message.as_str(), f.is_settled()), ("outside_coverage", "Not in the US.", true));
        let whole = json!({ "success": false, "code": "THIRD_PARTY_DATA_TERMS_REQUIRED", "error": "Terms.", "requiresAction": { "type": "accept_terms", "url": "https://www.firecrawl.dev/app/terms" } });
        let f = named(403, failure(&whole["error"], &whole));
        assert_eq!(f.code, "THIRD_PARTY_DATA_TERMS_REQUIRED");
        assert_eq!(f.url.as_deref(), Some("https://www.firecrawl.dev/app/terms"));
        let odd = failure(&json!({ "code": "x", "message": "m" }), &json!({ "requiresAction": { "url": "javascript:alert(1)" } }));
        assert_eq!(odd.url, None);
    }

    #[test]
    fn an_answer_without_data_is_not_an_answer() {
        assert_eq!(one(&json!({ "creditsCost": 5 })).answer.unwrap_err().code, "bad_answer");
        assert_eq!(one(&json!({ "creditsCost": 5, "data": {} })), Reply { credits: Some(5), answer: Ok(json!({})) });
    }

    #[test]
    fn a_tool_that_asks_others_costs_what_they_do() {
        let of = |data: Value| one(&json!({ "creditsCost": 0, "data": data }));
        assert_eq!(of(json!({ "providerCredits": 15, "billingComplete": true })).credits, Some(15));
        assert_eq!(of(json!({ "providerCredits": 15, "billingComplete": false })).credits, None, "more may come");
    }

    #[test]
    fn a_source_that_did_not_answer_is_not_an_empty_one() {
        let of = |status: &str, note: Value| {
            one(&json!({ "data": { "providerCredits": 5, "layers": { "deeds": { "status": status, "records": [], "note": note } } } }))
        };
        assert!(of("empty", Value::Null).answer.is_ok() && of("no_coverage", Value::Null).answer.is_ok());
        let down = of("error", json!("The county is down."));
        assert_eq!((down.credits, down.answer.unwrap_err()), (Some(5), Failure::new("unfinished", "The county is down.")));
        assert!(of("skipped", Value::Null).answer.unwrap_err().message.contains("limit"));
        let some = json!({ "data": { "layers": { "deeds": { "status": "error" }, "tax": { "status": "hit" } } } });
        assert!(one(&some).answer.is_ok(), "the other one is an answer");
    }

    #[test]
    fn a_list_without_a_list_does_not_replace_the_last_one() {
        let of = |options: Value, data: Value| Call::new("firecrawl", "place/history", options).checked(Reply { credits: Some(0), answer: Ok(data) }).answer;
        assert_eq!(of(json!({}), json!({ "available_layers": [] })).unwrap_err().code, "bad_answer");
        assert!(of(json!({}), json!({ "available_layers": [{ "name": "crops" }] })).is_ok());
        assert!(of(json!({ "layers": ["crops"] }), json!({ "layers": {} })).is_ok(), "only the list");
    }

    #[test]
    fn a_long_call_goes_alone() {
        let c = |capability: &str, options: Value| Call::new("firecrawl", capability, options);
        let mut calls = vec![c("place/history", json!({ "layers": ["deeds"] })), c("place/history", json!({}))];
        calls.extend((0..10).map(|_| c("other", json!({}))));
        assert_eq!(requests(&calls), [(1..11).collect(), vec![11], vec![0]]);
    }
}
