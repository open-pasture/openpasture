//! Alexandria, Firecrawl's library of data providers, behind the farm's own
//! key. Everything that asks it for something goes through [`run`]: the land
//! library ([`crate::library`]), the agents' tools, the command line and the
//! app. So the key never leaves this server, every request is on record with
//! who made it and what it cost, an answer already paid for is read from here,
//! and nobody spends past the farm's daily limit.

pub mod client;
pub(crate) mod routes;

use chrono::{DateTime, Utc};
pub use client::{Call, Failure, Service};
use futures::{StreamExt, stream};
use op_core::{Actor, Ctx, time};
pub use routes::{router, tools};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::Row;

pub const SECRET: &str = "firecrawl_api_key";
const SETTINGS_KEY: &str = "alexandria";
/// What nearly every call costs, for one whose price isn't known.
pub const USUAL_CREDITS: i64 = 5;
/// Requests under way at once, for one asker.
const AT_ONCE: usize = 3;
/// A request that never came back (the server stopped) is given up after this.
const STALE: chrono::Duration = chrono::Duration::minutes(15);
/// Answers agents and people asked for are kept this long.
const KEEP_DAYS: i64 = 90;
/// The catalogue is asked again after this.
const CATALOGUE_FRESH: chrono::Duration = chrono::Duration::hours(24);
const FIND: (&str, &str) = ("firecrawl", "find-tools");

/// Rows whose answers [`calls`] doesn't list: looking through the catalogue is free.
const NOT_FIND: &str = "NOT (provider = 'firecrawl' AND capability = 'find-tools')";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Credits spent in any 24 hours, at most. 0 stops all spending.
    pub daily_credits: i64,
    /// Whether the land library fetches and refreshes by itself, or only when someone asks.
    pub automatic: bool,
}

impl Default for Limits {
    /// Enough for a farm's first day: its history, photos and records at once.
    fn default() -> Self {
        Self { daily_credits: 200, automatic: true }
    }
}

pub async fn limits(ctx: &Ctx) -> anyhow::Result<Limits> {
    Ok(ctx.store().get_setting_json(SETTINGS_KEY).await?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

pub async fn set_limits(ctx: &Ctx, l: &Limits) -> anyhow::Result<()> {
    ctx.store().set_setting_json(SETTINGS_KEY, &serde_json::to_value(l)?).await
}

pub fn key(ctx: &Ctx) -> Option<String> {
    ctx.secrets().get(SECRET).ok().flatten().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty())
}

/// Credits spent since `since`, with what running requests may still cost.
pub async fn spent(ctx: &Ctx, since: DateTime<Utc>) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(credits), 0) FROM alexandria_calls WHERE at > ?").bind(time::to_db(&since)).fetch_one(ctx.db()).await?)
}

pub async fn spent_today(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<i64> {
    spent(ctx, now - chrono::Duration::hours(24)).await
}

/// One question, and how it may be answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub call: Call,
    /// An answer older than this is asked for again; `None`: it never changes.
    pub fresh_for: Option<chrono::Duration>,
    /// The most it is expected to cost, held back from the daily limit while it runs.
    pub credits: i64,
    /// The land library reads the answer later.
    pub keep: bool,
}

impl Want {
    pub fn key(&self) -> String {
        call_key(&self.call)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub at: DateTime<Utc>,
    /// Paid now; 0 for an answer that was already here.
    pub credits: i64,
    pub stored: bool,
    pub data: Value,
}

/// The same for the same question, however its options are ordered.
pub fn call_key(c: &Call) -> String {
    fn write(v: &Value, out: &mut String) {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<_> = m.iter().collect();
                keys.sort_by_key(|(k, _)| *k);
                out.push('{');
                for (k, v) in keys {
                    out.push_str(&Value::from(k.as_str()).to_string());
                    out.push(':');
                    write(v, out);
                    out.push(',');
                }
                out.push('}');
            }
            Value::Array(a) => {
                out.push('[');
                for v in a {
                    write(v, out);
                    out.push(',');
                }
                out.push(']');
            }
            v => out.push_str(&v.to_string()),
        }
    }
    let mut text = format!("{}/{} ", c.provider, c.capability);
    write(&c.options, &mut text);
    Sha256::digest(text.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// What is on record for a question: its last answer, and why the last try after it failed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stored {
    pub answer: Option<Answer>,
    pub failed: Option<(DateTime<Utc>, Failure)>,
    pub running: bool,
}

pub async fn stored(ctx: &Ctx, call: &Call) -> anyhow::Result<Stored> {
    stored_key(ctx, &call_key(call), time::now()).await
}

async fn stored_key(ctx: &Ctx, key: &str, now: DateTime<Utc>) -> anyhow::Result<Stored> {
    let mut out = Stored::default();
    let ok = sqlx::query("SELECT id, at, data FROM alexandria_calls WHERE key = ? AND status = 'ok' AND data IS NOT NULL ORDER BY id DESC LIMIT 1")
        .bind(key)
        .fetch_optional(ctx.db())
        .await?;
    let mut answered = 0i64;
    if let Some(r) = ok {
        answered = r.try_get("id")?;
        let data: String = r.try_get("data")?;
        out.answer = Some(Answer { at: time::from_db(&r.try_get::<String, _>("at")?)?, credits: 0, stored: true, data: serde_json::from_str(&data)? });
    }
    let last = sqlx::query("SELECT at, status, error FROM alexandria_calls WHERE key = ? AND id > ? ORDER BY id DESC LIMIT 1")
        .bind(key)
        .bind(answered)
        .fetch_optional(ctx.db())
        .await?;
    if let Some(r) = last {
        let at = time::from_db(&r.try_get::<String, _>("at")?)?;
        out.running = r.try_get::<String, _>("status")? == "running" && now - at < STALE;
        out.failed = r.try_get::<Option<String>, _>("error")?.and_then(|e| serde_json::from_str(&e).ok()).map(|f| (at, f));
    }
    Ok(out)
}

/// Answer each question, from the record when it is fresh enough there, else
/// by asking (`again`: ask anyway). In the order asked. Only a database error
/// is an `Err`.
pub async fn run(ctx: &Ctx, s: &Service, by: &Actor, wants: &[Want], again: bool) -> anyhow::Result<Vec<Result<Answer, Failure>>> {
    let now = time::now();
    let mut out: Vec<Option<Result<Answer, Failure>>> = vec![None; wants.len()];
    for (slot, w) in out.iter_mut().zip(wants).filter(|_| !again) {
        if let Some(a) = stored(ctx, &w.call).await?.answer
            && w.fresh_for.is_none_or(|f| now - a.at < f)
        {
            *slot = Some(Ok(a));
        }
    }
    let ask: Vec<usize> = (0..wants.len()).filter(|i| out[*i].is_none()).collect();
    if !ask.is_empty() {
        let Some(key) = key(ctx) else {
            for i in ask {
                out[i] = Some(Err(Failure::new("no_key", "This needs a Firecrawl API key. The owner adds it in Settings, Land data.")));
            }
            return Ok(out.into_iter().flatten().collect());
        };
        // Each is on record, with what it may cost, before it is sent: two at once can't pass the limit together.
        let mut held: Vec<(usize, i64)> = Vec::new();
        let limit = limits(ctx).await?.daily_credits;
        let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
        sqlx::query("UPDATE alexandria_calls SET status = 'error', error = ? WHERE status = 'running' AND at < ?")
            .bind(serde_json::to_string(&Failure::new("no_reply", "The server stopped before the answer came."))?)
            .bind(time::to_db(&(now - STALE)))
            .execute(&mut *tx)
            .await?;
        let mut spent: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(credits), 0) FROM alexandria_calls WHERE at > ?")
            .bind(time::to_db(&(now - chrono::Duration::hours(24))))
            .fetch_one(&mut *tx)
            .await?;
        for i in ask {
            let w = &wants[i];
            let running: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM alexandria_calls WHERE key = ? AND status = 'running'").bind(w.key()).fetch_one(&mut *tx).await?;
            if running > 0 {
                out[i] = Some(Err(Failure::new("busy", "This is being looked up already.")));
                continue;
            }
            if w.credits > 0 && spent + w.credits > limit {
                let left = (limit - spent).max(0);
                let m = format!(
                    "This may cost {} credits and {left} are left of the farm's {limit} for 24 hours. The owner sets the limit in Settings, Land lookups.",
                    w.credits
                );
                out[i] = Some(Err(Failure::new("daily_limit", m)));
                continue;
            }
            spent += w.credits;
            let id = sqlx::query(
                "INSERT INTO alexandria_calls (at, by, provider, capability, options, key, status, credits, keep) VALUES (?, ?, ?, ?, ?, ?, 'running', ?, ?)",
            )
            .bind(time::to_db(&now))
            .bind(serde_json::to_string(by)?)
            .bind(&w.call.provider)
            .bind(&w.call.capability)
            .bind(w.call.options.to_string())
            .bind(w.key())
            .bind(w.credits)
            .bind(w.keep)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
            held.push((i, id));
        }
        tx.commit().await?;
        // By itself, so an answer is paid for once and kept even when whoever asked stops waiting.
        let (ctx, s) = (ctx.clone(), s.clone());
        let calls: Vec<Call> = held.iter().map(|(i, _)| wants[*i].call.clone()).collect();
        let ids: Vec<i64> = held.iter().map(|(_, id)| *id).collect();
        let replies = tokio::spawn(async move {
            let (ctx, s, key, calls, ids) = (&ctx, &s, &key, &calls, &ids);
            let request = |at: Vec<usize>| async move {
                let batch: Vec<Call> = at.iter().map(|n| calls[*n].clone()).collect();
                let replies = client::send(s, key, &op_core::id::new_id("opa"), &batch).await;
                for (n, r) in at.iter().zip(&replies) {
                    record(ctx, ids[*n], &call_key(&calls[*n]), r).await?;
                }
                anyhow::Ok(at.into_iter().zip(replies).collect::<Vec<_>>())
            };
            // Every one runs to its end: a record that failed to save is no reason to drop answers on their way.
            let done: Vec<_> = stream::iter(client::requests(calls)).map(request).buffer_unordered(AT_ONCE).collect().await;
            done.into_iter().collect::<anyhow::Result<Vec<_>>>()
        });
        for (n, r) in replies.await??.into_iter().flatten() {
            let i = held[n].0;
            let credits = r.credits.unwrap_or(wants[i].credits);
            out[i] = Some(r.answer.map(|data| Answer { at: now, credits, stored: false, data }));
        }
    }
    Ok(out.into_iter().flatten().collect())
}

async fn record(ctx: &Ctx, id: i64, key: &str, r: &client::Reply) -> anyhow::Result<()> {
    let (status, error, data) = match &r.answer {
        Ok(data) => ("ok", None, Some(data.to_string())),
        Err(f) => ("error", Some(serde_json::to_string(f)?), None),
    };
    let ok = data.is_some();
    let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
    sqlx::query("UPDATE alexandria_calls SET status = ?, credits = COALESCE(?, credits), error = ?, data = ? WHERE id = ?")
        .bind(status)
        // Without a price, what was held back for it stays spent: the limit is a promise.
        .bind(r.credits)
        .bind(error)
        .bind(data)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if ok {
        sqlx::query("UPDATE alexandria_calls SET data = NULL WHERE key = ? AND id < ? AND data IS NOT NULL").bind(key).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Clear answers nobody reads any more; what was asked and what it cost stays.
pub async fn tidy(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query("UPDATE alexandria_calls SET data = NULL WHERE keep = 0 AND data IS NOT NULL AND at < ?")
        .bind(time::to_db(&(now - chrono::Duration::days(KEEP_DAYS))))
        .execute(ctx.db())
        .await?;
    Ok(())
}

/// One entry of the catalogue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tool {
    pub provider: String,
    pub capability: String,
    pub name: String,
    pub description: String,
    pub credits: i64,
    /// `credits` is for each record it answers with.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub per_record: bool,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub options: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub response: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub examples: Value,
}

/// Look through the catalogue. Free. `options` are Find Tools' own.
pub async fn find(ctx: &Ctx, s: &Service, by: &Actor, options: Value) -> anyhow::Result<Result<(Vec<Tool>, Option<i64>), Failure>> {
    let want = Want { call: Call::new(FIND.0, FIND.1, options), fresh_for: Some(CATALOGUE_FRESH), credits: 0, keep: false };
    Ok(run(ctx, s, by, &[want], false).await?.remove(0).map(|a| (catalogue(&a.data), a.data["total"].as_i64())))
}

fn catalogue(data: &Value) -> Vec<Tool> {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let provider = text(&i["execute"]["provider"]).or_else(|| text(&i["provider"]))?;
            let capability = text(&i["execute"]["capability"]).or_else(|| text(&i["capability"]))?;
            Some(Tool {
                name: text(&i["name"]).unwrap_or_else(|| capability.clone()),
                description: text(&i["description"]).unwrap_or_default(),
                credits: i["creditsCost"].as_i64().unwrap_or(USUAL_CREDITS),
                per_record: i["perRecord"].as_bool().unwrap_or(false),
                options: i["options"].clone(),
                response: i["response"].clone(),
                examples: i["examples"].clone(),
                provider,
                capability,
            })
        })
        .collect()
}

fn entry_options(provider: &str, capability: &str, expand: &[&str]) -> Value {
    // Exactly the catalogue's own name: one it doesn't know fails the whole search.
    json!({ "providers": [provider], "capabilities": [capability], "level": "tools", "expand": expand, "limit": 20 })
}

fn entry_of(tools: Vec<Tool>, provider: &str, capability: &str) -> Option<Tool> {
    tools.into_iter().find(|t| t.provider == provider && t.capability == capability)
}

/// One capability's entry, with its options; `Ok(None)` when the catalogue doesn't have it.
pub async fn look_up(ctx: &Ctx, s: &Service, by: &Actor, provider: &str, capability: &str, expand: &[&str]) -> anyhow::Result<Result<Option<Tool>, Failure>> {
    Ok(match find(ctx, s, by, entry_options(provider, capability, expand)).await? {
        Ok((tools, _)) => Ok(entry_of(tools, provider, capability)),
        Err(f) if not_listed(&f) => Ok(None),
        Err(f) => Err(f),
    })
}

/// How the catalogue says it has nothing by that name.
fn not_listed(f: &Failure) -> bool {
    f.code == "invalid_option" && f.message.to_lowercase().starts_with("unknown or unavailable")
}

/// [`look_up`] as last answered, asking nobody.
pub async fn known(ctx: &Ctx, provider: &str, capability: &str, expand: &[&str]) -> anyhow::Result<Option<Tool>> {
    let was = stored(ctx, &Call::new(FIND.0, FIND.1, entry_options(provider, capability, expand))).await?.answer;
    Ok(was.and_then(|a| entry_of(catalogue(&a.data), provider, capability)))
}

/// The most a call is expected to cost: its own `max_credits` or the tool's
/// default for it, else the price in the catalogue.
fn expected(tool: Option<&Tool>, options: &Value) -> i64 {
    let listed = |k: &str| tool?.options.as_array()?.iter().find(|o| o["name"] == k)?["default"].as_i64();
    let n = |k: &str| options.get(k).and_then(Value::as_i64).or_else(|| listed(k)).filter(|v| *v >= 0);
    let priced = tool.map_or(USUAL_CREDITS, |t| if t.per_record { t.credits * n("limit").unwrap_or(25) } else { t.credits });
    n("max_credits").map_or(priced, |m| m.max(priced))
}

/// Ask for something by name, as agents, the command line and the app do. The
/// price is looked up first (free), so a dear call meets the limit before it is made.
pub async fn ask(ctx: &Ctx, s: &Service, by: &Actor, call: Call, again: bool) -> anyhow::Result<Result<Answer, Failure>> {
    if (call.provider.as_str(), call.capability.as_str()) == FIND {
        return Ok(Err(Failure::new("invalid_input", "Look through the catalogue with find instead: it is free.")));
    }
    // An answer already here needs no price.
    if !again && let Some(a) = stored(ctx, &call).await?.answer.filter(|a| time::now() - a.at < ASKED_FRESH) {
        return Ok(Ok(a));
    }
    let tool = match look_up(ctx, s, by, &call.provider, &call.capability, &["options"]).await? {
        Ok(Some(t)) => Some(t),
        Ok(None) => {
            let m = format!("Alexandria has no {}/{}. Find what it has first.", call.provider, call.capability);
            return Ok(Err(Failure::new("unknown_capability", m)));
        }
        // The catalogue is down but the call may not be.
        Err(f) if matches!(f.code.as_str(), "no_key" | "bad_key" | "no_credits") => return Ok(Err(f)),
        Err(_) => None,
    };
    let want = Want { credits: expected(tool.as_ref(), &call.options), call, fresh_for: Some(ASKED_FRESH), keep: false };
    Ok(run(ctx, s, by, &[want], again).await?.remove(0))
}

/// The same question again within this gets the answer already here.
const ASKED_FRESH: chrono::Duration = chrono::Duration::hours(12);

/// The record, newest first.
pub async fn calls(ctx: &Ctx, limit: i64) -> anyhow::Result<Vec<Value>> {
    let sql =
        format!("SELECT id, at, by, provider, capability, options, status, credits, error FROM alexandria_calls WHERE {NOT_FIND} ORDER BY id DESC LIMIT ?");
    let rows = sqlx::query(&sql).bind(limit).fetch_all(ctx.db()).await?;
    let json_of = |t: Option<String>| t.and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null);
    rows.iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<i64, _>("id")?,
                "at": r.try_get::<String, _>("at")?,
                "by": json_of(r.try_get("by")?),
                "provider": r.try_get::<String, _>("provider")?,
                "capability": r.try_get::<String, _>("capability")?,
                "options": json_of(r.try_get("options")?),
                "status": r.try_get::<String, _>("status")?,
                "credits": r.try_get::<i64, _>("credits")?,
                "error": json_of(r.try_get("error")?),
            }))
        })
        .collect()
}

/// Where the farm's account with Alexandria stands.
pub async fn status(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<Value> {
    let limits = limits(ctx).await?;
    Ok(json!({
        "key": key(ctx).is_some(),
        "daily_credits": limits.daily_credits,
        "automatic": limits.automatic,
        "spent_today": spent_today(ctx, now).await?,
        "spent_30_days": spent(ctx, now - chrono::Duration::days(30)).await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_question_has_the_same_key() {
        let a = Call::new("p", "c", json!({ "a": 1, "b": { "x": [1, 2], "y": null } }));
        let b = Call::new("p", "c", json!({ "b": { "y": null, "x": [1, 2] }, "a": 1 }));
        assert_eq!(call_key(&a), call_key(&b));
        assert_ne!(call_key(&a), call_key(&Call::new("p", "c", json!({ "a": 1, "b": { "x": [2, 1], "y": null } }))));
        assert_ne!(call_key(&a), call_key(&Call::new("p", "d", a.options.clone())));
    }

    #[test]
    fn a_call_is_expected_to_cost_what_it_can() {
        let t = |credits, per_record| Tool {
            provider: "p".into(),
            capability: "c".into(),
            name: String::new(),
            description: String::new(),
            credits,
            per_record,
            options: Value::Null,
            response: Value::Null,
            examples: Value::Null,
        };
        assert_eq!(expected(None, &json!({})), USUAL_CREDITS);
        assert_eq!(expected(Some(&t(2, false)), &json!({ "limit": 100 })), 2);
        assert_eq!(expected(Some(&t(2, true)), &json!({ "limit": 100 })), 200);
        assert_eq!(expected(Some(&t(0, false)), &json!({ "max_credits": 25 })), 25);
        // Free in the catalogue, and it may spend a hundred unless told otherwise.
        let meta = Tool { options: json!([{ "name": "max_credits", "default": 100 }]), ..t(0, false) };
        assert_eq!((expected(Some(&meta), &json!({})), expected(Some(&meta), &json!({ "max_credits": 0 }))), (100, 0));
    }
}
