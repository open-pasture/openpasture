//! `/api/library`: what is on record about the farm or a paddock on any day,
//! asking for what is missing, the photos, research, and a question to the
//! farm's brain. Plus the agents' tools for the same.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use op_brain::{AskError, AskRequest, Depth};
use op_core::tools::{ToolCall, ToolSpec};
use op_core::{ApiError, ApiJson, ApiResult, Ctx, Identity, Polygon, Role, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Due, Layer, NOTES, Scope, What, asking, fetch, look, photo_png, research};
use crate::alexandria::routes::refuse;
use crate::alexandria::{self, Service};

pub fn router() -> Router<Ctx> {
    Router::new()
        .route("/api/library/land", get(look_route).post(fetch_route))
        .route("/api/library/photos/{id}", get(photo_route))
        .route("/api/library/research", post(research_route))
        .route("/api/library/ask", post(ask_route))
        .route("/api/library/ask/{id}", get(answer_route))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct About {
    /// A paddock's id, or its name.
    paddock_id: Option<String>,
    geometry: Option<Value>,
    date: Option<String>,
    layers: Option<Vec<String>>,
    /// Kinds of record, by the names the records list them under.
    kinds: Vec<String>,
    /// Ask again for what changes, though it is fresh.
    again: bool,
}

impl About {
    async fn read(&self, ctx: &Ctx) -> ApiResult<What> {
        let day = match self.date.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => {
                let day: NaiveDate = d.parse().map_err(|_| ApiError::bad_request("date must be YYYY-MM-DD."))?;
                if day > time::now().date_naive() {
                    return Err(ApiError::bad_request("date can't be in the future. The forecast is in the land report."));
                }
                Some(day)
            }
            None => None,
        };
        let layers = match &self.layers {
            Some(l) if !l.is_empty() => l
                .iter()
                .map(|n| Layer::parse(n).ok_or_else(|| ApiError::bad_request(format!("No layer {n}. Use {}.", Layer::ALL.map(Layer::name).join(", ")))))
                .collect::<ApiResult<_>>()?,
            _ => Layer::ALL.to_vec(),
        };
        let scope = match (self.paddock_id.as_deref().map(str::trim).filter(|p| !p.is_empty()), self.geometry.as_ref().filter(|g| !g.is_null())) {
            (Some(p), None) => {
                let all = ctx.store().list_paddocks().await?;
                let found = all.iter().find(|x| x.id == p).or_else(|| all.iter().find(|x| x.name.eq_ignore_ascii_case(p)));
                let p = found.ok_or_else(|| ApiError::not_found(format!("No paddock {p}.")))?;
                Scope { kind: "paddock", id: Some(p.id.clone()), name: Some(p.name.clone()), shape: p.geometry.clone() }
            }
            (None, Some(g)) => {
                let shape: Polygon = serde_json::from_value::<Polygon>(g.clone())
                    .map_err(|e| ApiError::bad_request(format!("geometry must be a GeoJSON Polygon: {e}")))?
                    .validated()?;
                Scope { kind: "shape", id: None, name: None, shape }
            }
            (None, None) => {
                Scope::farm(ctx).await?.ok_or_else(|| ApiError::conflict("Draw the farm boundary on the map first: it says which ground to look up."))?
            }
            _ => return Err(ApiError::bad_request("Give paddock_id or geometry, not both.")),
        };
        Ok(What { scope, day, layers, kinds: self.kinds.iter().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).collect() })
    }
}

async fn look_with_credits(ctx: &Ctx, w: &What, list: bool) -> ApiResult<Value> {
    let mut v = look(ctx, w, list).await?;
    let daily = alexandria::limits(ctx).await?.daily_credits;
    let left = (daily - alexandria::spent_today(ctx, time::now()).await?).max(0);
    v["credits"] = json!({ "daily": daily, "left": left });
    v["asking"] = json!(asking());
    Ok(v)
}

async fn look_route(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Json<Value>> {
    let geometry = match q.get("geometry") {
        Some(g) => Some(serde_json::from_str(g).map_err(|_| ApiError::bad_request("geometry must be a GeoJSON Polygon."))?),
        None => None,
    };
    let names = |k: &str| q.get(k).map(|l| l.split(',').map(str::to_owned).collect::<Vec<_>>());
    let about = About {
        paddock_id: q.get("paddock_id").cloned(),
        geometry,
        date: q.get("date").cloned(),
        layers: names("layers"),
        kinds: names("kinds").unwrap_or_default(),
        again: false,
    };
    // As an agent reads it: without the long series, with how to read the rest.
    let brief = q.get("brief").is_some_and(|b| b == "true");
    let mut v = look_with_credits(&ctx, &about.read(&ctx).await?, !brief).await?;
    if brief {
        v["notes"] = json!(NOTES);
    }
    Ok(Json(v))
}

/// Long enough for a refusal or a quick source; the rest is read as it comes.
const SOON: Duration = Duration::from_secs(3);

/// Ask for what is missing. Answers with what is on record by then; `asking`
/// says more is on its way.
async fn fetch_route(State(ctx): State<Ctx>, identity: Identity, ApiJson(b): ApiJson<About>) -> ApiResult<Json<Value>> {
    identity.require(Role::Manager)?;
    let w = b.read(&ctx).await?;
    let (c, by, what) = (ctx.clone(), identity.actor(), w.clone());
    let due = if b.again { Due::All } else { Due::Failed };
    let job = tokio::spawn(async move { fetch(&c, &Service::default(), &by, &what, due).await });
    let refused = match tokio::time::timeout(SOON, job).await {
        Ok(done) => done.map_err(anyhow::Error::from)??,
        Err(_) => vec![],
    };
    let mut v = look_with_credits(&ctx, &w, true).await?;
    if let Some(f) = refused.into_iter().next() {
        v["refused"] = json!(f);
    }
    Ok(Json(v))
}

async fn photo_route(State(ctx): State<Ctx>, Path(id): Path<i64>) -> ApiResult<impl IntoResponse> {
    let png = photo_png(&ctx, id).await?.ok_or_else(|| ApiError::not_found("No such photo."))?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], png))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResearchBody {
    q: String,
}

async fn research_route(State(ctx): State<Ctx>, identity: Identity, ApiJson(b): ApiJson<ResearchBody>) -> ApiResult<Json<Value>> {
    identity.require(Role::Manager)?;
    let q: String = b.q.trim().chars().take(300).collect();
    if q.len() < 3 {
        return Err(ApiError::bad_request("Say what to look for."));
    }
    Ok(Json(research::search(&ctx, &Service::default(), &identity.actor(), &q).await?.map_err(refuse)?))
}

// ---- asking the farm's brain ------------------------------------------------

/// A question under way or answered. Kept in memory: an answer nobody read
/// before a restart is asked for again.
#[derive(Debug, Clone, Default)]
struct Asked {
    id: String,
    steps: Vec<String>,
    done: Option<Result<String, String>>,
}

static ASKED: LazyLock<Mutex<VecDeque<Asked>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
const KEEP_ASKED: usize = 50;
const MOST_CHARS: usize = 1500;

fn update(id: &str, f: impl FnOnce(&mut Asked)) {
    if let Some(a) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|a| a.id == id) {
        f(a);
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskBody {
    question: String,
    #[serde(default)]
    paddock_id: Option<String>,
    #[serde(default)]
    date: Option<String>,
}

/// The farm's brain answers from the library and Alexandria, with the tools
/// the asker's role has. 202 with an id to read the answer by.
async fn ask_route(State(ctx): State<Ctx>, identity: Identity, ApiJson(b): ApiJson<AskBody>) -> ApiResult<(StatusCode, Json<Value>)> {
    identity.require(Role::Manager)?;
    let question: String = b.question.trim().chars().take(1000).collect();
    if question.is_empty() {
        return Err(ApiError::bad_request("Ask something."));
    }
    let w = About { paddock_id: b.paddock_id, date: b.date, ..Default::default() }.read(&ctx).await?;
    let brain = op_brain::resolve(&ctx).await.map_err(|e| ApiError::conflict(format!("The decision engine can't answer: {e:#}.")))?;
    let mut land = look(&ctx, &w, false).await?;
    land["notes"] = json!(NOTES);
    let context = json!({ "farm": ctx.store().get_farm().await?.map(|f| f.name), "units": ctx.settings().await?.units, "land_library": land });
    let id = op_core::id::new_id("ask");
    {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        asked.push_back(Asked { id: id.clone(), ..Default::default() });
        while asked.len() > KEEP_ASKED {
            asked.pop_front();
        }
    }
    let (log, mut steps) = tokio::sync::mpsc::unbounded_channel::<String>();
    let of = id.clone();
    tokio::spawn(async move {
        while let Some(line) = steps.recv().await {
            update(&of, |a| a.steps.push(line));
        }
    });
    let req = AskRequest { question, context, tools: ctx.tool_runner(identity, &["run_sql"]), max_chars: MOST_CHARS, depth: Depth::RESEARCH, log: Some(log) };
    let of = id.clone();
    tokio::spawn(async move {
        let answer = brain.ask(req).await.map_err(|e| match e {
            AskError::Unsupported => "The decision engine chosen in Settings doesn't answer questions. Claude, OpenAI and compatible ones do.".to_owned(),
            AskError::Failed(e) => {
                tracing::warn!("a question about the land failed: {e:#}");
                format!("No answer: {e:#}")
            }
        });
        update(&of, |a| a.done = Some(answer));
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "id": id }))))
}

async fn answer_route(State(_): State<Ctx>, identity: Identity, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    identity.require(Role::Manager)?;
    let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|a| a.id == id).cloned();
    let a = asked.ok_or_else(|| ApiError::not_found("That question is gone. Ask it again."))?;
    let (answer, error) = match a.done {
        Some(Ok(t)) => (Some(t), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    Ok(Json(json!({ "id": a.id, "done": answer.is_some() || error.is_some(), "steps": a.steps, "answer": answer, "error": error })))
}

/// One tool that only reads, and one that spends: a role allows them apart.
pub fn tools() -> [ToolSpec; 2] {
    let schema = json!({
        "type": "object",
        "properties": {
            "paddock_id": { "type": "string", "description": "A paddock's id or name. Without it or geometry: the whole farm." },
            "geometry": { "type": "object", "description": "GeoJSON Polygon, [longitude, latitude]." },
            "date": { "type": "string", "description": "YYYY-MM-DD, a past day. Without it: now." },
            "layers": { "type": "array", "items": { "type": "string", "enum": Layer::ALL.map(Layer::name) }, "description": "Only these. Default all." },
            "kinds": { "type": "array", "items": { "type": "string" }, "description": "Kinds of record, by their names in records.data.layers and records.data.more, with layers: [\"records\"]. look_up_land then gives all of each, fetch_land looks up these and not the usual ones." }
        },
        "required": [],
        "additionalProperties": false
    });
    async fn read(c: &ToolCall) -> ApiResult<What> {
        serde_json::from_value::<About>(c.args.clone()).map_err(|e| ApiError::bad_request(e.to_string()))?.read(&c.ctx).await
    }
    async fn told(c: &ToolCall, w: &What) -> ApiResult<Value> {
        let mut v = look_with_credits(&c.ctx, w, false).await?;
        v["notes"] = json!(NOTES);
        Ok(v)
    }
    [
        ToolSpec {
            name: "look_up_land",
            description: "Everything on record about the farm, a paddock or any shape on it, now or on a past day: its land data (slope, soils, flood zones, greenness, standing grass), weather alerts, a past day's weather since 1940, drought since 2000, rain and temperature by month since 1895 against normal, satellite photo dates since 2016, and where Alexandria has them records of the place: grass grown by year, deeds, zoning, crops, fires, old maps and more. Free. missing lists what isn't on record yet: fetch_land gets it. notes says how to read it.",
            input_schema: schema.clone(),
            read: true,
            brain: true,
            min_role: Role::Viewer,
            run: ToolSpec::run_fn(|c: ToolCall| async move { told(&c, &read(&c).await?).await }),
        },
        ToolSpec {
            name: "fetch_land",
            description: "Ask Alexandria for what look_up_land says is missing for this ground and day, then answer as look_up_land does. It costs Firecrawl credits within the farm's daily limit (missing says about how many) and can take a minute, so name only the layers that matter.",
            input_schema: schema,
            read: true,
            brain: true,
            // It spends the owner's credits. A brain run gets it with its token.
            min_role: Role::Manager,
            run: ToolSpec::run_fn(|c: ToolCall| async move {
                let w = read(&c).await?;
                let refused = fetch(&c.ctx, &Service::default(), &c.identity.actor(), &w, Due::Failed).await?;
                let mut v = told(&c, &w).await?;
                if let Some(f) = refused.into_iter().next() {
                    v["refused"] = json!(f);
                }
                Ok(v)
            }),
        },
    ]
}
