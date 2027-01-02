//! What each command does, and the words of every reply. Replies are GSM-7
//! and at most 320 characters on SMS (1,000 on WhatsApp); names people typed
//! (herds, paddocks, tags) are made GSM-7 and cut to fit. Numbers go through
//! `op_core::units`, times are farm time.
//!
//! Security (field-ready §8.1 #33): approving a MOVE or HOLD by text always
//! needs the decision's code from its approval text ("Y 4821"): a caller ID
//! can be faked, the code can't be guessed in five tries. A bare Y (or Y and
//! a list number) gets the decision's text back with its code. Every
//! approval by text is texted to the farm's owners as well (not the one who
//! approved). A decision the safety gate holds (a road, the farm boundary, a
//! no-go zone) can't be approved by text at all: only in the app, on the
//! map. N, LATER and STOP MOVE, the safe direction, still work bare within
//! `approve_window_h` of our last alert or brief to that number
//! ([`last_prompt_to`]); after that they need the code too. Five wrong codes
//! in an hour from one number and codes from it stop counting for the hour.
//! Roles: answering, LATER and STOP MOVE need a manager; OK a hand; STATUS,
//! WHERE and questions anyone on the farm.
//!
//! A bare Y or N answers the decision the newest text that asked this number
//! about one was about ([`ASKS`]: the decision's own text, a brief, a LATER
//! reminder), and only while that decision still waits and no other text in
//! the window asked about another one that still waits (then it gets the
//! numbered list). When it doesn't wait (it was answered or replaced), or
//! nothing asked, nothing is decided: the reply names what is waiting now,
//! with its code, and that text is what the next bare Y answers. A code
//! names its decision by the newest `decision_waiting` alert for it, open or
//! resolved by hand, while the decision waits.

use chrono::{DateTime, Duration, Utc};
use op_brain::{AskError, AskRequest, Depth};
use op_core::alert::{AlertStatus, MessageLog};
use op_core::store::decision_from_row;
use op_core::time::{now, opt_from_db, to_db};
use op_core::units::Fmt;
use op_core::users::User;
use op_core::{Actor, Ctx, DbEnum, Decision, DecisionStatus, Herd, Identity, MoveStatus, Paddock, Role, Via};
use op_engine::cycle::{self, Response};
use serde_json::{Value, json};
use sqlx::Row;

use super::commands::{Command, Pick};
use super::{TextingConfig, can, reply_max, state};
use crate::engine::store;
use crate::text::{self, TextCtx, gsm7, septets};

pub const OPTED_OUT: &str = "You won't get openpasture messages here. Reply START to get them again.";
pub const OPTED_IN: &str = "You'll get openpasture messages here again.";
pub const VERIFIED: &str = "Phone verified. Reply STATUS any time.";
/// Wrong codes one number may text in an hour.
pub const MAX_WRONG_CODES: i64 = 5;
/// How the inbound text of a wrong code is marked (its `error`).
pub const WRONG_CODE: &str = "Wrong code.";
/// A "later" asks again after this long.
pub const LATER_MIN: i64 = 60;
/// Names in texts are cut to this many characters.
const NAME_MAX: usize = 30;

/// What a command came to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Out {
    /// The reply, if any.
    pub text: Option<String>,
    /// The decision it was about, kept on the reply.
    pub decision_id: Option<String>,
    /// Kept on the inbound text as its `error` (e.g. a wrong code).
    pub note: Option<String>,
    /// The reply asks about `decision_id` (Y or N), so the next bare Y or N
    /// answers that decision.
    pub prompt: bool,
}

impl Out {
    fn say(t: impl Into<String>) -> Self {
        Out { text: Some(t.into()), ..Default::default() }
    }
}

/// The person as a responder on records.
pub fn actor(user: &User) -> Actor {
    Actor { via: Via::Text, user_id: Some(user.id.clone()), name: Some(user.name.clone()) }
}

/// The person as a caller of read tools.
pub fn identity(user: &User) -> Identity {
    Identity { role: user.role, user_id: Some(user.id.clone()), name: Some(user.name.clone()), via: Via::Text }
}

/// Cut to `max` GSM-7 septets.
pub fn cut(s: &str, max: usize) -> String {
    let mut n = 0;
    let mut out = String::new();
    for c in s.chars() {
        n += septets(c.encode_utf8(&mut [0; 4]));
        if n > max {
            break;
        }
        out.push(c);
    }
    out
}

/// A name for a text: GSM-7 and at most 30 characters.
pub fn nm(s: &str) -> String {
    cut(&gsm7(s), NAME_MAX).trim().to_owned()
}

/// `s` in at most `max` septets, ending on a whole word with "..." when cut.
pub fn fit(s: &str, max: usize) -> String {
    if septets(s) <= max {
        return s.to_owned();
    }
    let head = cut(s, max.saturating_sub(3));
    let head = match head.rfind(' ') {
        Some(i) if i > max / 2 => &head[..i],
        _ => head.as_str(),
    };
    format!("{}...", head.trim_end_matches([' ', ',', '.', ';', ':']))
}

/// Lines joined by newlines while they fit; "+k more" for the rest.
fn fit_lines(lines: &[String], max: usize) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let more = lines.len() - i - 1;
        let tail = if more > 0 { format!("\n+{more} more") } else { String::new() };
        let next = if out.is_empty() { l.clone() } else { format!("{out}\n{l}") };
        if septets(&next) + septets(&tail) <= max || (out.is_empty() && more == 0) {
            out = next;
            continue;
        }
        if out.is_empty() {
            return fit(l, max);
        }
        return format!("{out}\n+{} more", lines.len() - i);
    }
    fit(&out, max)
}

/// Every text a person can send.
pub fn commands_text(cfg: &TextingConfig) -> String {
    format!(
        "Texts I answer: Y or N to a decision (add its code after {} h), LATER, OK to ack, STATUS, WHERE and a tag, STOP MOVE. STOP ends all texts.",
        cfg.approve_window_h
    )
}

pub async fn run(ctx: &Ctx, cfg: &TextingConfig, msg: &MessageLog, user: &User, cmd: Command) -> anyhow::Result<Out> {
    let now = now();
    match cmd {
        Command::Answer { approve, pick } => answer(ctx, cfg, msg, user, approve, &pick, now).await,
        Command::Later(pick) => later(ctx, cfg, msg, user, &pick, now).await,
        Command::Ack => ack(ctx, user, now).await,
        Command::Status => Ok(Out::say(status(ctx, now, reply_max(&msg.channel)).await?)),
        Command::Where(tag) => Ok(Out::say(where_is(ctx, &tag, now).await?)),
        Command::StopMove(pick) => stop_move(ctx, cfg, msg, user, &pick, now).await,
        _ => Ok(Out::default()),
    }
}

// ---- the reply window and codes -------------------------------------------------------

/// When we last texted `address` something that asks for an answer: an alert
/// (the decision prompt among them) or a brief. Replies don't count, or
/// texting us anything would open the window for whoever can fake that
/// number's caller id.
/// A relay host's outbox holds other farms' texts too (idempotency keys
/// `relay:<key>:…`): they never open this farm's window or ask about its
/// decisions.
pub async fn last_prompt_to(ctx: &Ctx, address: &str) -> anyhow::Result<Option<DateTime<Utc>>> {
    let (t,): (Option<String>,) = sqlx::query_as(
        "SELECT MAX(created_at) FROM messages WHERE address = ? AND direction = 'out' AND kind IN ('alert', 'brief') AND status IN ('sending', 'sent', 'delivered')
           AND (idempotency_key IS NULL OR idempotency_key NOT LIKE 'relay:%')",
    )
    .bind(address)
    .fetch_one(ctx.db())
    .await?;
    opt_from_db(t)
}

/// SQL over a `messages` row `m` of this farm: the text asked its person to
/// answer decision `m.decision_id` with Y or N. That is the decision's own
/// text (its `decision_waiting` alert), a brief that asks, a LATER reminder,
/// or a reply that named a decision to answer. Other alerts about a decision
/// (a stalled move) don't ask; neither do a relay host's texts for other farms.
pub const ASKS: &str = "m.decision_id IS NOT NULL AND (m.idempotency_key IS NULL OR m.idempotency_key NOT LIKE 'relay:%') AND (
       (m.kind = 'alert' AND EXISTS (SELECT 1 FROM alerts a WHERE a.id = m.alert_id AND a.kind = 'decision_waiting'))
    OR m.kind = 'brief'
    OR (m.kind = 'reply' AND (m.idempotency_key LIKE 'later:%' OR m.idempotency_key LIKE 'prompt:%')))";

/// Whether message `id` of this farm asks its person about a decision ([`ASKS`]).
pub async fn asks_for_answer(ctx: &Ctx, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(&format!("SELECT EXISTS (SELECT 1 FROM messages m WHERE m.id = ? AND {ASKS})")).bind(id).fetch_one(ctx.db()).await?)
}

/// The decisions texts that reached `address` since `since` asked about,
/// newest text first, each once.
async fn prompted_decisions(ctx: &Ctx, address: &str, since: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let ids: Vec<String> = sqlx::query_scalar(&format!(
        "SELECT m.decision_id FROM messages m WHERE m.address = ? AND m.direction = 'out' AND m.status IN ('sending', 'sent', 'delivered')
           AND m.created_at >= ? AND {ASKS}
         ORDER BY m.created_at DESC, m.rowid DESC LIMIT 50"
    ))
    .bind(address)
    .bind(to_db(&since))
    .fetch_all(ctx.db())
    .await?;
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

async fn in_window(ctx: &Ctx, cfg: &TextingConfig, address: &str, now: DateTime<Utc>) -> anyhow::Result<bool> {
    Ok(last_prompt_to(ctx, address).await?.is_some_and(|t| now - t <= Duration::hours(cfg.approve_window_h as i64)))
}

/// Reserve one code try for `address` before the code is looked at: at most
/// [`MAX_WRONG_CODES`] an hour, counted in one statement, so a burst of
/// texts can't all get past the count. `None`: none left. A right code gives
/// its try back ([`refund`]).
async fn reserve_try(ctx: &Ctx, address: &str, now: DateTime<Utc>) -> anyhow::Result<Option<i64>> {
    let r = sqlx::query(
        "INSERT INTO sms_code_attempts (address, at) SELECT ?1, ?2
         WHERE (SELECT COUNT(*) FROM sms_code_attempts WHERE address = ?1 AND at >= ?3) < ?4",
    )
    .bind(address)
    .bind(to_db(&now))
    .bind(to_db(&(now - Duration::hours(1))))
    .bind(MAX_WRONG_CODES)
    .execute(ctx.db())
    .await?;
    Ok((r.rows_affected() == 1).then(|| r.last_insert_rowid()))
}

async fn refund(ctx: &Ctx, attempt: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM sms_code_attempts WHERE id = ?").bind(attempt).execute(ctx.db()).await?;
    Ok(())
}

/// How long a decision's code answers from a phone after its text went
/// there: at least a day, or the reply window when that is longer.
pub const CODE_VALID_H: i64 = 24;

/// Decisions `code` answers for a text from `address`: their code, and their
/// text went to this phone within [`CODE_VALID_H`]. A code is no key to
/// decisions texted to someone else, or long ago.
async fn decisions_for_code(ctx: &Ctx, cfg: &TextingConfig, address: &str, code: &str, now: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let valid = CODE_VALID_H.max(cfg.approve_window_h as i64);
    let asked = prompted_decisions(ctx, address, now - Duration::hours(valid)).await?;
    Ok(decisions_by_code(ctx, code).await?.into_iter().filter(|d| asked.contains(d)).collect())
}

/// Decisions whose newest `decision_waiting` alert carries `code`, open or
/// resolved (by hand, while the decision still waits, or since it was answered).
async fn decisions_by_code(ctx: &Ctx, code: &str) -> anyhow::Result<Vec<String>> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT a.targets FROM alerts a WHERE a.kind = 'decision_waiting' AND json_extract(a.data, '$.code') = ?
           AND NOT EXISTS (SELECT 1 FROM alerts b WHERE b.key = a.key AND (b.opened_at > a.opened_at OR (b.opened_at = a.opened_at AND b.id > a.id)))
         ORDER BY a.opened_at DESC",
    )
    .bind(code)
    .fetch_all(ctx.db())
    .await?;
    let mut out = Vec::new();
    for (targets,) in rows {
        let t: Vec<(String, String)> = serde_json::from_str(&targets).unwrap_or_default();
        for (k, id) in t {
            if k == "decision" && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    Ok(out)
}

// ---- decisions --------------------------------------------------------------------------

/// Proposed decisions a text can answer (MOVE, STAY, HOLD), oldest first,
/// in the person's herds when they chose some.
pub async fn pending(ctx: &Ctx, user: &User) -> anyhow::Result<Vec<Decision>> {
    let rows =
        sqlx::query("SELECT * FROM decisions WHERE status = ? ORDER BY created_at, id").bind(DecisionStatus::Proposed.as_db()).fetch_all(ctx.db()).await?;
    let (prefs, _) = crate::routing::prefs::get(ctx, &user.id).await?;
    let mut out = Vec::new();
    for r in &rows {
        let d = decision_from_row(r)?;
        if !answerable(&d) {
            continue;
        }
        if prefs.herds.as_ref().is_some_and(|hs| !hs.contains(&d.herd_id)) {
            continue;
        }
        out.push(d);
    }
    Ok(out)
}

/// The decision's action as stored ("MOVE", "STAY", "NEEDS_INFO", "HOLD"),
/// so actions added later read without a new match arm.
fn action(d: &Decision) -> String {
    d.action.map(|a| a.as_db()).unwrap_or_default()
}

/// A decision a text can answer: a MOVE, STAY or HOLD proposal.
fn answerable(d: &Decision) -> bool {
    matches!(action(d).as_str(), "MOVE" | "STAY" | "HOLD")
}

async fn decision(ctx: &Ctx, id: &str) -> anyhow::Result<Option<Decision>> {
    let row = sqlx::query("SELECT * FROM decisions WHERE id = ?").bind(id).fetch_optional(ctx.db()).await?;
    row.map(|r| decision_from_row(&r)).transpose()
}

fn herd_name(herds: &[Herd], id: &str) -> String {
    herds.iter().find(|h| h.id == id).map_or_else(|| "Herd".to_owned(), |h| nm(&h.name))
}

fn paddock_name(paddocks: &[Paddock], id: Option<&str>) -> Option<String> {
    paddocks.iter().find(|p| Some(p.id.as_str()) == id).map(|p| nm(&p.name))
}

/// Where a MOVE goes: its paddock, else the paddock holding the target's middle.
fn move_target(d: &Decision, paddocks: &[Paddock]) -> String {
    paddock_name(paddocks, d.to_paddock_id.as_deref())
        .or_else(|| {
            let c = d.geometry.as_ref()?.interior_point()?;
            paddocks.iter().filter(|p| p.geometry.contains(c)).min_by(|a, b| a.area_ha.total_cmp(&b.area_ha)).map(|p| nm(&p.name))
        })
        .unwrap_or_else(|| "the new boundary".into())
}

/// "Cows: move to P4", "Cows: stay in P3", "Cows: hold today's strip".
pub fn phrase(d: &Decision, herds: &[Herd], paddocks: &[Paddock]) -> String {
    let herd = herd_name(herds, &d.herd_id);
    let here = herds.iter().find(|h| h.id == d.herd_id).and_then(|h| paddock_name(paddocks, h.paddock_id.as_deref()));
    match action(d).as_str() {
        "MOVE" => format!("{herd}: move to {}", move_target(d, paddocks)),
        "STAY" => match here {
            Some(p) => format!("{herd}: stay in {p}"),
            None => format!("{herd}: stay"),
        },
        "HOLD" => format!("{herd}: hold today's strip"),
        _ => format!("{herd}: a decision"),
    }
}

/// The numbered list last texted to a person, while the reply window lasts.
async fn saved_list(ctx: &Ctx, cfg: &TextingConfig, user: &User, kind: &str, now: DateTime<Utc>) -> anyhow::Result<Option<Vec<String>>> {
    let Some(s) = state::get(ctx, &format!("list:{}", user.id)).await? else { return Ok(None) };
    if s.ran_at.is_none_or(|t| now - t > Duration::hours(cfg.approve_window_h as i64)) {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(s.cursor.as_deref().unwrap_or("null")).unwrap_or(Value::Null);
    if v["kind"] != kind {
        return Ok(None);
    }
    Ok(v["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()))
}

async fn save_list(ctx: &Ctx, user: &User, kind: &str, ids: &[String]) -> anyhow::Result<()> {
    state::ok(ctx, &format!("list:{}", user.id), Some(&json!({ "kind": kind, "ids": ids }).to_string()), None).await
}

/// "2 decisions waiting. 1 Cows: move to P4. 2 Heifers: stay in P3. Reply Y or N and the number, like Y 1."
fn list_text(what: &str, items: &[String], how: &str, max: usize) -> String {
    let tail = format!(" {how}");
    let mut out = format!("{} {what} waiting.", items.len());
    for (i, it) in items.iter().enumerate() {
        let next = format!("{out} {}. {it}.", i + 1);
        if septets(&next) + septets(&tail) > max {
            break;
        }
        out = next;
    }
    fit(&format!("{out}{tail}"), max)
}

/// The decision a Y, N or LATER means. `Err` is the reply instead.
#[allow(clippy::too_many_arguments)]
async fn pick_decision(
    ctx: &Ctx,
    cfg: &TextingConfig,
    msg: &MessageLog,
    user: &User,
    pick: &Pick,
    verb: &str,
    need_window: bool,
    now: DateTime<Utc>,
) -> anyhow::Result<Result<Decision, Out>> {
    let max = reply_max(&msg.channel);
    match pick {
        Pick::Code(code) => {
            let Some(attempt) = reserve_try(ctx, &msg.address, now).await? else {
                return Ok(Err(Out::say("Too many wrong codes from this number. Try again in an hour.")));
            };
            let mut found = Vec::new();
            for id in decisions_for_code(ctx, cfg, &msg.address, code, now).await? {
                if let Some(d) = decision(ctx, &id).await?.filter(|d| d.status == DecisionStatus::Proposed) {
                    found.push(d);
                }
            }
            if !found.is_empty() {
                refund(ctx, attempt).await?;
            }
            match found.len() {
                0 => Ok(Err(Out { text: Some(format!("No decision waits on code {code}.")), note: Some(WRONG_CODE.into()), ..Default::default() })),
                1 => Ok(Ok(found.remove(0))),
                _ => Ok(Err(Out::say(format!("Code {code} fits more than one decision. Answer in the app.")))),
            }
        }
        Pick::Only | Pick::Number(_) if need_window && !in_window(ctx, cfg, &msg.address, now).await? => {
            Ok(Err(Out::say(format!("Add the code from the decision's text, like {verb} 4821."))))
        }
        Pick::Only => {
            let all = pending(ctx, user).await?;
            let since = now - Duration::hours(cfg.approve_window_h as i64);
            let mut asked = Vec::new();
            for id in prompted_decisions(ctx, &msg.address, since).await? {
                asked.extend(decision(ctx, &id).await?);
            }
            let waits = |d: &Decision| d.status == DecisionStatus::Proposed && answerable(d);
            match asked.first().cloned() {
                // The decision the text they answer asked about, still waiting,
                // and the only one their texts asked about that still waits.
                Some(d) if waits(&d) && !asked[1..].iter().any(waits) => Ok(Ok(d)),
                // Texts asked about more than one that still waits: which one
                // isn't clear, so the numbered list (nothing is decided).
                Some(d) if waits(&d) => {
                    let mut list = all;
                    for a in asked.into_iter().filter(|a| waits(a)) {
                        if !list.iter().any(|x| x.id == a.id) {
                            list.push(a);
                        }
                    }
                    list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
                    Ok(Err(waiting_reply(ctx, user, None, list, verb, max, now).await?))
                }
                // It was answered or replaced since: say so and what waits now.
                Some(gone) => {
                    let herds = ctx.store().list_herds().await?;
                    let paddocks = ctx.store().list_paddocks().await?;
                    let head = gone_text(&gone, &herds, &paddocks);
                    let same: Vec<Decision> = all.iter().filter(|d| d.herd_id == gone.herd_id).cloned().collect();
                    let waiting = if same.is_empty() { all } else { same };
                    Ok(Err(waiting_reply(ctx, user, Some(&head), waiting, verb, max, now).await?))
                }
                // Nothing asked about one. LATER only sets a reminder, so it may take the only one.
                None if verb == "LATER" && all.len() == 1 => Ok(Ok(all.into_iter().next().expect("one"))),
                None => Ok(Err(waiting_reply(ctx, user, None, all, verb, max, now).await?)),
            }
        }
        Pick::Number(i) => {
            let Some(ids) = saved_list(ctx, cfg, user, "decision", now).await? else {
                // No list was texted to pick from: text it (nothing is decided).
                let all = pending(ctx, user).await?;
                return Ok(Err(waiting_reply(ctx, user, None, all, verb, max, now).await?));
            };
            let Some(id) = ids.get(i - 1) else { return Ok(Err(Out::say(format!("There's no decision {i}. Reply {verb} for the list.")))) };
            match decision(ctx, id).await? {
                Some(d) if d.status == DecisionStatus::Proposed => Ok(Ok(d)),
                _ => Ok(Err(Out::say(format!("Decision {i} is already answered.")))),
            }
        }
    }
}

/// "Cows: move to P4 was replaced." and the like, for a decision a text
/// asked about that no longer waits.
fn gone_text(d: &Decision, herds: &[Herd], paddocks: &[Paddock]) -> String {
    let what = phrase(d, herds, paddocks);
    match d.status {
        DecisionStatus::Superseded => format!("{what} was replaced."),
        DecisionStatus::Approved | DecisionStatus::Applied => format!("{what} is already approved."),
        DecisionStatus::Rejected => format!("{what} was rejected."),
        _ => format!("{what} isn't waiting any more."),
    }
}

/// The reply when a Y, N or LATER doesn't name a waiting decision: `head`
/// (what happened to the one asked about), then what waits: its prompt with
/// its code (the next bare Y answers that one), or the numbered list.
#[allow(clippy::too_many_arguments)]
async fn waiting_reply(ctx: &Ctx, user: &User, head: Option<&str>, waiting: Vec<Decision>, verb: &str, max: usize, now: DateTime<Utc>) -> anyhow::Result<Out> {
    let lead = head.map(|h| format!("{} ", fit(h, 150))).unwrap_or_default();
    match waiting.as_slice() {
        [] => Ok(Out::say(head.map_or_else(|| "No decision is waiting for an answer.".to_owned(), |h| fit(h, max)))),
        [one] => Ok(Out { text: Some(format!("{lead}{}", prompt(ctx, one, now).await?)), decision_id: Some(one.id.clone()), note: None, prompt: true }),
        many => {
            let herds = ctx.store().list_herds().await?;
            let paddocks = ctx.store().list_paddocks().await?;
            let ids: Vec<String> = many.iter().map(|d| d.id.clone()).collect();
            save_list(ctx, user, "decision", &ids).await?;
            let items: Vec<String> = many.iter().map(|d| phrase(d, &herds, &paddocks)).collect();
            let how = if verb == "LATER" { "Reply LATER and the number, like LATER 1." } else { "Reply Y or N and the number, like Y 1." };
            Ok(Out::say(format!("{lead}{}", list_text("decisions", &items, how, max - septets(&lead)))))
        }
    }
}

/// Y or N.
async fn answer(ctx: &Ctx, cfg: &TextingConfig, msg: &MessageLog, user: &User, approve: bool, pick: &Pick, now: DateTime<Utc>) -> anyhow::Result<Out> {
    if !can(user, Role::Manager) {
        return Ok(Out::say("Your role can't answer decisions."));
    }
    let d = match pick_decision(ctx, cfg, msg, user, pick, if approve { "Y" } else { "N" }, true, now).await? {
        Ok(d) => d,
        Err(out) => return Ok(out),
    };
    // Approving needs the code: what it would approve goes back, with its code.
    if approve && acts_on_collars(&d) && !matches!(pick, Pick::Code(_)) {
        let text = match code_of(ctx, &d.id).await? {
            Some(code) => format!("To approve, reply Y {code}. {}", prompt(ctx, &d, now).await?),
            None => {
                let (herds, paddocks) = (ctx.store().list_herds().await?, ctx.store().list_paddocks().await?);
                format!("{} has no code to approve by text. Approve it in the app, or reply N.", phrase(&d, &herds, &paddocks))
            }
        };
        return Ok(Out { text: Some(fit(&text, reply_max(&msg.channel))), decision_id: Some(d.id), prompt: true, ..Default::default() });
    }
    let how = if approve { Response::Approve } else { Response::Reject };
    match cycle::respond(ctx, &d.id, how, None, None, actor(user)).await {
        Ok(done) => {
            let herds = ctx.store().list_herds().await?;
            let paddocks = ctx.store().list_paddocks().await?;
            if approve {
                tell_owners(ctx, msg, user, &done, &herds, &paddocks).await;
            }
            Ok(Out { text: Some(answered(&done, &herds, &paddocks)), decision_id: Some(done.id.clone()), ..Default::default() })
        }
        // The safety gate holds it: only a person looking at the map may send it.
        Err(e) if e.details.as_ref().is_some_and(|d| d.contains_key("findings")) => {
            let found: Vec<String> = e
                .details
                .as_ref()
                .and_then(|d| d["findings"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|f| f["text"].as_str().map(str::to_owned))
                .collect();
            let text = format!("Not approved: {}. Approve it in the app, where it shows on the map.", found.join("; "));
            Ok(Out { text: Some(fit(&gsm7(&text), 160)), decision_id: Some(d.id), ..Default::default() })
        }
        Err(e) if e.status.is_client_error() => Ok(Out { text: Some(fit(&gsm7(&e.message), 160)), decision_id: Some(d.id), ..Default::default() }),
        Err(e) => anyhow::bail!("answering {}: {}", d.id, e.message),
    }
}

/// A MOVE or HOLD changes what the collars get; approving one needs its code.
fn acts_on_collars(d: &Decision) -> bool {
    matches!(action(d).as_str(), "MOVE" | "HOLD")
}

/// The code of a decision's newest `decision_waiting` alert.
async fn code_of(ctx: &Ctx, decision_id: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT json_extract(data, '$.code') FROM alerts WHERE key = ? ORDER BY opened_at DESC, id DESC LIMIT 1")
        .bind(format!("decision_waiting:{decision_id}"))
        .fetch_optional(ctx.db())
        .await?
        .flatten())
}

/// Text the farm's owners (with a verified phone, not opted out, not the
/// one who approved) that a decision was approved by text, on the channel
/// it came in on. Failures are logged; the approval stands.
async fn tell_owners(ctx: &Ctx, msg: &MessageLog, by: &User, d: &Decision, herds: &[Herd], paddocks: &[Paddock]) {
    let what = phrase(d, herds, paddocks);
    let text = fit(&gsm7(&format!("{} approved by text from {}: {what}. Reply STOP MOVE to stop it.", by.name, msg.address)), text::MAX_ALERT);
    let owners = match op_core::users::list_users(ctx).await {
        Ok(u) => u,
        Err(e) => return tracing::warn!("telling the owners about a texted approval: {e:#}"),
    };
    for o in owners.into_iter().filter(|o| o.role == Role::Owner && o.id != by.id && o.disabled_at.is_none() && o.phone_verified_at.is_some()) {
        let Some(phone) = o.phone.clone() else { continue };
        match crate::routing::prefs::get(ctx, &o.id).await {
            Ok((_, true)) => continue,
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("telling the owners about a texted approval: {e:#}");
                continue;
            }
        }
        let out = op_core::messages::Outbound {
            idempotency_key: format!("approved:{}:{}", msg.id, o.id),
            channel: super::reply_channel(&msg.channel).into(),
            to: phone,
            text: text.clone(),
            subject: None,
            kind: "reply".into(),
            alert_id: None,
            decision_id: Some(d.id.clone()),
            user_id: Some(o.id.clone()),
        };
        if let Err(e) = op_core::messages::enqueue(ctx, out).await {
            tracing::warn!(owner = %o.id, "telling the owner about a texted approval: {e:#}");
        }
    }
}

/// The reply once a decision is answered.
fn answered(d: &Decision, herds: &[Herd], paddocks: &[Paddock]) -> String {
    let herd = herd_name(herds, &d.herd_id);
    match (d.status, action(d).as_str()) {
        (DecisionStatus::Rejected, _) => format!("Rejected. Nothing sent for {herd}."),
        (_, "HOLD") => format!("{herd} holds today's strip."),
        (DecisionStatus::Applied, "MOVE") => format!("Approved. {herd} moving to {}.", move_target(d, paddocks)),
        (_, "MOVE") => format!("Approved. Sending {herd} to {}.", move_target(d, paddocks)),
        (_, "STAY") => format!("Approved. {}.", phrase(d, herds, paddocks).replacen(": stay", " stays", 1)),
        (s, _) => format!("{herd}: decision {}.", s.as_db()),
    }
}

/// The approval prompt of a waiting decision again: its `decision_waiting`
/// alert's text with its code (the newest one, even if a hand resolved it
/// while the decision still waits), else "Cows: move to P4? Reply Y or N".
pub async fn prompt(ctx: &Ctx, d: &Decision, now: DateTime<Utc>) -> anyhow::Result<String> {
    let row = sqlx::query("SELECT * FROM alerts WHERE key = ? ORDER BY opened_at DESC, id DESC LIMIT 1")
        .bind(format!("decision_waiting:{}", d.id))
        .fetch_optional(ctx.db())
        .await?;
    if let Some(r) = row {
        let a = store::alert_from_row(&r)?;
        return Ok(text::alert_text(&a, None, &TextCtx::of(ctx, now).await?));
    }
    let herds = ctx.store().list_herds().await?;
    let paddocks = ctx.store().list_paddocks().await?;
    Ok(fit(&format!("{}? Reply Y or N", phrase(d, &herds, &paddocks)), text::MAX_ALERT))
}

/// LATER: ask again in an hour on this channel, if still waiting then.
async fn later(ctx: &Ctx, cfg: &TextingConfig, msg: &MessageLog, user: &User, pick: &Pick, now: DateTime<Utc>) -> anyhow::Result<Out> {
    if !can(user, Role::Manager) {
        return Ok(Out::say("Your role can't answer decisions."));
    }
    let d = match pick_decision(ctx, cfg, msg, user, pick, "LATER", false, now).await? {
        Ok(d) => d,
        Err(out) => return Ok(out),
    };
    let due = now + Duration::minutes(LATER_MIN);
    sqlx::query("INSERT INTO text_reminders (user_id, decision_id, channel, address, due_at, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&user.id)
        .bind(&d.id)
        .bind(super::reply_channel(&msg.channel))
        .bind(&msg.address)
        .bind(to_db(&due))
        .bind(to_db(&now))
        .execute(ctx.db())
        .await?;
    let tz = TextCtx::of(ctx, now).await?.tz;
    Ok(Out { text: Some(format!("OK. I'll ask again at {}.", text::clock(due, tz))), decision_id: Some(d.id), ..Default::default() })
}

// ---- alerts -------------------------------------------------------------------------------

/// OK: ack every alert the last alert text to this person covered. A
/// decision's own text isn't one: acking it would leave the decision waiting
/// while the reply read like an answer, so OK passes over it.
async fn ack(ctx: &Ctx, user: &User, now: DateTime<Utc>) -> anyhow::Result<Out> {
    if !can(user, Role::Hand) {
        return Ok(Out::say("Your role can't ack alerts."));
    }
    let last: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT m.id, m.alert_id FROM messages m WHERE m.user_id = ? AND m.direction = 'out' AND m.kind = 'alert' AND m.alert_id IS NOT NULL
           AND m.status IN ('sending', 'sent', 'delivered')
           AND NOT EXISTS (SELECT 1 FROM alerts a WHERE a.id = m.alert_id AND a.kind = 'decision_waiting')
         ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1",
    )
    .bind(&user.id)
    .fetch_optional(ctx.db())
    .await?;
    let Some((message_id, first)) = last else {
        let asked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages m JOIN alerts a ON a.id = m.alert_id WHERE m.user_id = ? AND m.direction = 'out' AND a.kind = 'decision_waiting')",
        )
        .bind(&user.id)
        .fetch_one(ctx.db())
        .await?;
        return Ok(Out::say(if asked { "A decision takes Y or N, not OK." } else { "No alert has been texted to you." }));
    };
    let mut ids: Vec<String> = first.into_iter().collect();
    for (id,) in sqlx::query_as::<_, (String,)>("SELECT alert_id FROM alert_notifications WHERE message_id = ? ORDER BY rowid")
        .bind(&message_id)
        .fetch_all(ctx.db())
        .await?
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut acked = Vec::new();
    let mut was = Vec::new();
    for id in &ids {
        let Some(a) = store::get(ctx, id).await? else { continue };
        if a.status == AlertStatus::Open {
            acked.push(store::ack(ctx, id, &actor(user), now).await.map_err(|e| anyhow::anyhow!(e.message))?);
        } else {
            was.push(a);
        }
    }
    let titles = |v: &[op_core::alert::Alert]| -> String {
        let mut s: Vec<String> = v.iter().take(3).map(|a| nm(&a.title)).collect();
        if v.len() > 3 {
            s.push(format!("+{}", v.len() - 3));
        }
        s.join(", ")
    };
    Ok(Out::say(match (acked.len(), was.as_slice()) {
        (0, [one]) if one.status == AlertStatus::Resolved => format!("{} is already resolved.", nm(&one.title)),
        (0, [one]) => format!("{} is already acked.", nm(&one.title)),
        (0, []) => "Nothing to ack.".to_owned(),
        (0, _) => "Those alerts are already acked or resolved.".to_owned(),
        (1, _) => format!("Acked: {}.", titles(&acked)),
        (n, _) => format!("Acked {n}: {}.", titles(&acked)),
    }))
}

// ---- status -------------------------------------------------------------------------------

/// What one herd looks like now.
#[derive(Debug, Clone)]
pub struct HerdFacts {
    pub herd: Herd,
    pub paddock: Option<String>,
    /// A running move: where to, and how far the back line has to go (m).
    pub moving: Option<(String, f64)>,
    /// Unresolved alerts (not the decision prompts), most urgent first.
    pub alerts: Vec<String>,
    /// Decisions waiting for an answer, as phrases.
    pub waiting: Vec<String>,
}

pub async fn facts(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<Vec<HerdFacts>> {
    let herds = ctx.store().list_herds().await?;
    let paddocks = ctx.store().list_paddocks().await?;
    let rows =
        sqlx::query("SELECT * FROM decisions WHERE status = ? ORDER BY created_at, id").bind(DecisionStatus::Proposed.as_db()).fetch_all(ctx.db()).await?;
    let proposed = rows.iter().map(decision_from_row).collect::<anyhow::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for h in &herds {
        let moving = match op_ingest::moves::current_move(ctx.db(), &h.id, now).await? {
            Some(m) if m.status == MoveStatus::Sweeping => {
                let to = decision(ctx, &m.decision_id).await?.map(|d| move_target(&d, &paddocks)).unwrap_or_else(|| {
                    m.target
                        .interior_point()
                        .and_then(|c| paddocks.iter().filter(|p| p.geometry.contains(c)).min_by(|a, b| a.area_ha.total_cmp(&b.area_ha)).map(|p| nm(&p.name)))
                        .unwrap_or_else(|| "the new boundary".into())
                });
                Some((to, m.remaining_m))
            }
            _ => None,
        };
        let q = store::ListQuery { filter: store::Filter::Active, herd_id: Some(&h.id), from: None, to: None, limit: 50 };
        let alerts = store::list(ctx, &q).await?.into_iter().filter(|a| a.kind != "decision_waiting").map(|a| a.title).collect();
        let waiting = proposed
            .iter()
            .filter(|d| d.herd_id == h.id && answerable(d))
            .map(|d| phrase(d, &herds, &paddocks).split_once(": ").map(|(_, p)| p.to_owned()).unwrap_or_default())
            .collect();
        out.push(HerdFacts { herd: h.clone(), paddock: paddock_name(&paddocks, h.paddock_id.as_deref()), moving, alerts, waiting });
    }
    Ok(out)
}

/// "Cows: 250 hd in P3. 2 open: 214 outside P3, 031 battery 14%. Waiting: move to P4." or,
/// during a move, "Cows: 250 hd moving to P4, 660 ft to go. …"
pub fn status_line(f: &HerdFacts, fmt: &Fmt) -> String {
    let mut s = format!("{}: {} hd", nm(&f.herd.name), f.herd.count);
    // While a move runs, the herd's paddock already names where it is going.
    match (&f.moving, &f.paddock) {
        (Some((to, left)), _) => s.push_str(&format!(" moving to {to}, {} to go.", fmt.len(*left))),
        (None, Some(p)) => s.push_str(&format!(" in {p}.")),
        (None, None) => s.push('.'),
    }
    if !f.alerts.is_empty() {
        let mut t: Vec<String> = f.alerts.iter().take(2).map(|a| nm(a)).collect();
        if f.alerts.len() > 2 {
            t.push(format!("+{}", f.alerts.len() - 2));
        }
        s.push_str(&format!(" {} open: {}.", f.alerts.len(), t.join(", ")));
    }
    if let Some(w) = f.waiting.first() {
        s.push_str(&format!(" Waiting: {w}."));
        if f.waiting.len() > 1 {
            s.push_str(&format!(" +{}", f.waiting.len() - 1));
        }
    }
    s
}

async fn status(ctx: &Ctx, now: DateTime<Utc>, max: usize) -> anyhow::Result<String> {
    let fmt = Fmt::of(ctx).await?;
    let lines: Vec<String> = facts(ctx, now).await?.iter().map(|f| status_line(f, &fmt)).collect();
    if lines.is_empty() {
        return Ok("No herds yet.".into());
    }
    Ok(fit_lines(&lines, max))
}

// ---- where --------------------------------------------------------------------------------

/// One animal (or collar) a WHERE names.
struct Found {
    herd_id: String,
    collar_id: Option<String>,
}

/// Active animals with this tag (any case), else collars with this name, in `herd` when given.
async fn find_tag(ctx: &Ctx, tag: &str, herd: Option<&str>) -> anyhow::Result<Vec<Found>> {
    let animals: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT herd_id, collar_id FROM animals WHERE lower(tag) = lower(?) AND removed_at IS NULL AND (?2 IS NULL OR herd_id = ?2) ORDER BY created_at, id",
    )
    .bind(tag.trim())
    .bind(herd)
    .fetch_all(ctx.db())
    .await?;
    if !animals.is_empty() {
        return Ok(animals.into_iter().map(|(herd_id, collar_id)| Found { herd_id, collar_id }).collect());
    }
    let collars: Vec<(String, String)> =
        sqlx::query_as("SELECT herd_id, id FROM collars WHERE lower(name) = lower(?) AND (?2 IS NULL OR herd_id = ?2) ORDER BY created_at, id")
            .bind(tag.trim())
            .bind(herd)
            .fetch_all(ctx.db())
            .await?;
    Ok(collars.into_iter().map(|(herd_id, c)| Found { herd_id, collar_id: Some(c) }).collect())
}

/// Where one collar is: `(place words with its age, map link)`, or why not.
async fn place_of(ctx: &Ctx, label: &str, collar_id: Option<&str>, now: DateTime<Utc>) -> anyhow::Result<Result<(String, String), String>> {
    let Some(collar_id) = collar_id else { return Ok(Err(format!("{label} has no collar."))) };
    let row = sqlx::query("SELECT * FROM collars WHERE id = ?").bind(collar_id).fetch_optional(ctx.db()).await?;
    let Some(collar) = row.map(|r| op_core::store::collar_from_row(&r)).transpose()? else { return Ok(Err(format!("No animal {label}."))) };
    let Some(fix) = collar.last_fix.clone() else { return Ok(Err(format!("{label} has no position yet."))) };
    let place = op_core::place::describe(ctx, fix.point).await?.map(|p| gsm7(&p));
    let [lon, lat] = fix.point;
    let link = format!("https://maps.google.com/?q={lat:.6},{lon:.6}");
    let age = text::age(fix.at, now);
    let head = if collar.state == op_core::FenceState::Outside { format!("{label} is outside") } else { label.to_owned() };
    let words = match place {
        Some(p) => format!("{head}, {p}, {age} ago."),
        None => format!("{head}, {age} ago."),
    };
    Ok(Ok((words, link)))
}

/// WHERE: an animal's last fix in words, how old it is, and a map link. A
/// tag used in more than one herd gets one line per herd and how to pick
/// ("WHERE 105 Cows"), never one of them quietly.
pub async fn where_is(ctx: &Ctx, tag: &str, now: DateTime<Utc>) -> anyhow::Result<String> {
    let mut label = nm(tag);
    let mut found = find_tag(ctx, tag, None).await?;
    if found.is_empty() {
        // "105 Cows", "105 in Cows": a tag and the herd it is in.
        let herds = ctx.store().list_herds().await?;
        let words: Vec<&str> = tag.split_whitespace().collect();
        for i in (1..words.len()).rev() {
            let rest = &words[i..];
            let rest = if rest.len() > 1 && rest[0].eq_ignore_ascii_case("in") { &rest[1..] } else { rest };
            let name = rest.join(" ");
            let Some(h) = herds.iter().find(|h| h.name.trim().eq_ignore_ascii_case(&name)) else { continue };
            let t = words[..i].join(" ");
            found = find_tag(ctx, &t, Some(&h.id)).await?;
            if !found.is_empty() {
                label = nm(&t);
                break;
            }
        }
    }
    match found.as_slice() {
        [] => Ok(format!("No animal {label}.")),
        [one] => Ok(match place_of(ctx, &label, one.collar_id.as_deref(), now).await? {
            Ok((words, link)) => format!("{} {link}", fit(&words, 320 - link.len() - 1)),
            Err(why) => why,
        }),
        many => {
            let herds = ctx.store().list_herds().await?;
            let mut many: Vec<&Found> = many.iter().collect();
            many.sort_by_key(|f| herd_name(&herds, &f.herd_id).to_lowercase());
            let mut lines = Vec::new();
            for f in &many {
                let herd = herd_name(&herds, &f.herd_id);
                let line = match place_of(ctx, &label, f.collar_id.as_deref(), now).await? {
                    Ok((words, _)) => words,
                    Err(why) => why,
                };
                lines.push(format!("{herd}: {line}"));
            }
            let example = herd_name(&herds, &many[0].herd_id);
            let head = format!("{} animals are tagged {label}.", many.len());
            let tail = format!(" Add the herd for a map link, like WHERE {label} {example}.");
            let body = fit(&format!("{head} {}", lines.join(" ")), 320 - septets(&tail));
            Ok(format!("{body}{tail}"))
        }
    }
}

// ---- stop move --------------------------------------------------------------------------

/// STOP MOVE: stop a running move where it is.
async fn stop_move(ctx: &Ctx, cfg: &TextingConfig, msg: &MessageLog, user: &User, pick: &Pick, now: DateTime<Utc>) -> anyhow::Result<Out> {
    if !can(user, Role::Manager) {
        return Ok(Out::say("Your role can't stop moves."));
    }
    let herds = ctx.store().list_herds().await?;
    let paddocks = ctx.store().list_paddocks().await?;
    let (prefs, _) = crate::routing::prefs::get(ctx, &user.id).await?;
    let rows = sqlx::query("SELECT herd_id, decision_id FROM moves WHERE status = 'sweeping' ORDER BY started_at, id").fetch_all(ctx.db()).await?;
    let mut running: Vec<(String, String)> = Vec::new();
    for r in &rows {
        running.push((r.try_get("herd_id")?, r.try_get("decision_id")?));
    }
    let herd_id = match pick {
        Pick::Code(code) => {
            let Some(attempt) = reserve_try(ctx, &msg.address, now).await? else {
                return Ok(Out::say("Too many wrong codes from this number. Try again in an hour."));
            };
            let ids = decisions_for_code(ctx, cfg, &msg.address, code, now).await?;
            match running.iter().find(|(_, d)| ids.contains(d)) {
                Some((h, _)) => {
                    refund(ctx, attempt).await?;
                    h.clone()
                }
                None => return Ok(Out { text: Some(format!("No running move has code {code}.")), note: Some(WRONG_CODE.into()), ..Default::default() }),
            }
        }
        _ if !in_window(ctx, cfg, &msg.address, now).await? => return Ok(Out::say("Add the code from the decision's text, like STOP MOVE 4821.")),
        Pick::Only => {
            let mine: Vec<&(String, String)> = running.iter().filter(|(h, _)| prefs.herds.as_ref().is_none_or(|hs| hs.contains(h))).collect();
            match mine.as_slice() {
                [] => return Ok(Out::say("No move is running.")),
                [one] => one.0.clone(),
                many => {
                    let ids: Vec<String> = many.iter().map(|(h, _)| h.clone()).collect();
                    save_list(ctx, user, "move", &ids).await?;
                    let mut items = Vec::new();
                    for (h, d) in many.iter() {
                        let to = decision(ctx, d).await?.map(|d| move_target(&d, &paddocks)).unwrap_or_else(|| "the new boundary".into());
                        items.push(format!("{} to {to}", herd_name(&herds, h)));
                    }
                    return Ok(Out::say(list_text("moves", &items, "Reply STOP MOVE and the number, like STOP MOVE 1.", reply_max(&msg.channel))));
                }
            }
        }
        Pick::Number(i) => {
            let ids = saved_list(ctx, cfg, user, "move", now).await?.unwrap_or_else(|| running.iter().map(|(h, _)| h.clone()).collect());
            match ids.get(i - 1) {
                Some(h) if running.iter().any(|(r, _)| r == h) => h.clone(),
                Some(_) => return Ok(Out::say(format!("Move {i} isn't running any more."))),
                None => return Ok(Out::say(format!("There's no move {i}. Reply STOP MOVE for the list."))),
            }
        }
    };
    let decision_id = running.iter().find(|(h, _)| *h == herd_id).map(|(_, d)| d.clone());
    match op_ingest::moves::stop_move(ctx, &herd_id).await {
        Ok(m) => {
            let fmt = Fmt::of(ctx).await?;
            let to = decision(ctx, &m.decision_id).await?.map(|d| move_target(&d, &paddocks)).unwrap_or_else(|| "the new boundary".into());
            let herd = herd_name(&herds, &herd_id);
            let text = if m.remaining_m >= 1.0 {
                format!("Stopped. {herd} keep the boundary they have, {} short of {to}.", fmt.len(m.remaining_m))
            } else {
                format!("Stopped. {herd} keep the boundary they have.")
            };
            Ok(Out { text: Some(text), decision_id, ..Default::default() })
        }
        Err(e) if e.status.is_client_error() => Ok(Out::say(fit(&gsm7(&e.message), 160))),
        Err(e) => anyhow::bail!("stopping the move: {}", e.message),
    }
}

// ---- verification by reply ------------------------------------------------------------

/// A 6-digit code texted back by a person with a pending verification.
/// `Some(reply)` when it verified the phone.
pub async fn confirm_code(ctx: &Ctx, user: &User, code: &str) -> anyhow::Result<Option<String>> {
    let pending: Option<(String,)> = sqlx::query_as("SELECT user_id FROM phone_codes WHERE user_id = ?").bind(&user.id).fetch_optional(ctx.db()).await?;
    if pending.is_none() {
        return Ok(None);
    }
    Ok(match crate::notify::verify::confirm(ctx, &user.id, code).await {
        Ok(_) => Some(VERIFIED.into()),
        Err(e) => {
            tracing::info!(user = %user.id, "a texted code didn't verify: {}", e.message);
            None
        }
    })
}

// ---- questions ------------------------------------------------------------------------

/// What a question gets to start from: the farm, its herds, alerts and
/// decisions, and who asks.
pub async fn summary(ctx: &Ctx, user: &User, now: DateTime<Utc>) -> anyhow::Result<Value> {
    let fmt = Fmt::of(ctx).await?;
    let farm = ctx.store().get_farm().await?;
    let tctx = TextCtx::of(ctx, now).await?;
    let herds: Vec<Value> = facts(ctx, now)
        .await?
        .iter()
        .map(|f| {
            let mut h = json!({ "name": f.herd.name, "head": f.herd.count, "species": f.herd.species });
            if let Some(p) = &f.paddock {
                h["paddock"] = json!(p);
            }
            if let Some((to, left)) = &f.moving {
                h["moving_to"] = json!(to);
                h["to_go"] = json!(fmt.len(*left));
            }
            if !f.alerts.is_empty() {
                h["open_alerts"] = json!(f.alerts);
            }
            if !f.waiting.is_empty() {
                h["waiting_for_an_answer"] = json!(f.waiting);
            }
            h
        })
        .collect();
    let paddocks: Vec<Value> = ctx.store().list_paddocks().await?.iter().map(|p| json!({ "name": p.name, "area": fmt.area(p.area_ha) })).collect();
    Ok(json!({
        "farm": farm.map(|f| f.name),
        "local_time": now.with_timezone(&tctx.tz).format("%a %Y-%m-%d %H:%M").to_string(),
        "units": fmt.units,
        "asked_by": { "name": user.name, "role": user.role },
        "herds": herds,
        "paddocks": paddocks,
    }))
}

/// Anything else: the farm's brain answers with read tools (never
/// `run_sql`). A brain that doesn't answer questions (Codex, the heuristic)
/// or isn't set up gets the command list back.
pub async fn ask(ctx: &Ctx, cfg: &TextingConfig, msg: &MessageLog, user: &User, question: &str) -> String {
    let max = reply_max(&msg.channel);
    let brain = match op_brain::resolve(ctx).await {
        Ok(b) => b,
        Err(e) => {
            tracing::info!("no brain for a texted question: {e:#}");
            return commands_text(cfg);
        }
    };
    let context = match summary(ctx, user, now()).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("farm summary for a texted question: {e:#}");
            Value::Null
        }
    };
    let req = AskRequest {
        question: question.to_owned(),
        context,
        tools: ctx.tool_runner(identity(user), &["run_sql"]),
        max_chars: max,
        depth: Depth::TEXT,
        log: None,
    };
    match brain.ask(req).await {
        Ok(answer) if msg.channel == "whatsapp" => answer.chars().take(max).collect(),
        Ok(answer) => fit(&gsm7(&answer), max),
        Err(AskError::Unsupported) => commands_text(cfg),
        Err(AskError::Failed(e)) => {
            tracing::warn!("a texted question failed: {e:#}");
            fit(&format!("No answer right now. {}", commands_text(cfg)), max)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_keeps_whole_words() {
        assert_eq!(fit("short", 10), "short");
        let s = "one two three four five six seven";
        let f = fit(s, 20);
        assert!(septets(&f) <= 20, "{f}");
        assert!(f.ends_with("..."), "{f}");
        assert_eq!(nm("Cow “Daisy” — 🐄 the very long name that goes on and on"), "Cow \"Daisy\" - the very long na");
    }

    #[test]
    fn lists_fit_and_say_how_to_pick() {
        let items: Vec<String> = (0..20).map(|i| format!("Herd number {i}: move to paddock {i}")).collect();
        let t = list_text("decisions", &items, "Reply Y or N and the number, like Y 1.", 320);
        assert!(septets(&t) <= 320, "{t}");
        assert!(t.starts_with("20 decisions waiting. 1. Herd number 0"), "{t}");
        assert!(t.ends_with("like Y 1."), "{t}");
    }

    #[test]
    fn the_command_list_is_one_text() {
        let t = commands_text(&TextingConfig::default());
        assert!(crate::text::is_gsm7(&t) && septets(&t) <= 160, "{} {t}", septets(&t));
    }
}
