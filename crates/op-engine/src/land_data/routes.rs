//! `/api/land-data`: where the import stands, a refresh, what the data says
//! about an area, and each layer's raw values. Plus the `describe_land` tool.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use op_core::tools::{ToolCall, ToolSpec};
use op_core::{ApiError, ApiResult, Ctx, Polygon, Role, time};
use serde_json::{Value, json};

use super::{area, boundary, describe, grass, layer, load_grid, refresh, scene, states, trees};

pub fn router() -> Router<Ctx> {
    Router::new()
        .route("/api/land-data", get(status_route))
        .route("/api/land-data/refresh", post(refresh_route))
        .route("/api/land-data/area", get(area_route))
        .route("/api/land-data/layers/{name}", get(layer_route))
        .route("/api/land-data/passes", get(passes_route))
        .route("/api/land-data/grass", get(grass_route))
        .route("/api/land-data/trees", get(trees_route))
}

async fn status_route(State(ctx): State<Ctx>) -> ApiResult<Json<Value>> {
    let grid = load_grid(&ctx).await?;
    let (passes, first, last): (i64, Option<String>, Option<String>) =
        sqlx::query_as("SELECT COUNT(*), MIN(date), MAX(date) FROM land_scenes WHERE clear > 0").fetch_one(ctx.db()).await?;
    Ok(Json(json!({
        "boundary": boundary(&ctx).await?.is_some(),
        "grid": grid.map(|g| json!({ "bbox": g.bbox(), "cell_m": g.cell_m, "nx": g.nx, "ny": g.ny })),
        "sources": states(&ctx).await?,
        "grass": grass::about(&ctx).await?.map(|a| a["date"].clone()),
        "satellite": { "passes": passes, "first": first, "last": last },
    })))
}

async fn refresh_route(State(ctx): State<Ctx>) -> ApiResult<StatusCode> {
    if boundary(&ctx).await?.is_none() {
        return Err(ApiError::conflict("Draw the farm boundary first: it says which ground to import."));
    }
    refresh(&ctx).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn area_route(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Json<Value>> {
    let geometry = match q.get("geometry") {
        Some(g) => Some(serde_json::from_str(g).map_err(|_| ApiError::bad_request("geometry must be a GeoJSON Polygon."))?),
        None => None,
    };
    Ok(Json(describe_one(&ctx, q.get("paddock_id").map(String::as_str), geometry).await?))
}

async fn describe_one(ctx: &Ctx, paddock_id: Option<&str>, geometry: Option<Value>) -> ApiResult<Value> {
    let shape: Polygon = match (paddock_id, geometry) {
        (Some(id), None) => ctx.store().get_paddock(id).await?.ok_or_else(|| ApiError::not_found(format!("No paddock {id}.")))?.geometry,
        (None, Some(g)) => {
            serde_json::from_value::<Polygon>(g).map_err(|e| ApiError::bad_request(format!("geometry must be a GeoJSON Polygon: {e}")))?.validated()?
        }
        _ => return Err(ApiError::bad_request("Give paddock_id or geometry.")),
    };
    let area_ha = crate::calc::round(shape.area_ha(), 2);
    let land = describe(ctx, &[("area".into(), shape)], time::now(), true).await?.remove("area");
    let Some(land) = land else {
        return Err(ApiError::not_found("No land data for that ground. It is imported for the ground inside the farm boundary and a margin around it."));
    };
    let mut v = serde_json::to_value(land).map_err(anyhow::Error::from)?;
    v["area_ha"] = json!(area_ha);
    v["notes"] = json!(area::NOTES);
    v["sources"] = json!(states(ctx).await?);
    if let Some(about) = grass::about(ctx).await? {
        v["grass_model"] = about;
    }
    Ok(v)
}

/// The days `layers/grass?date=` can show, oldest first, and how the model does.
async fn grass_route(State(ctx): State<Ctx>) -> ApiResult<Json<Value>> {
    let mut v = grass::about(&ctx).await?.ok_or_else(|| ApiError::not_found("No grass estimate yet. It needs the farm boundary and the weather."))?;
    v["days"] = json!(grass::frame_dates(&ctx).await?);
    Ok(Json(v))
}

/// Every tree that stands on the grid's ground.
async fn trees_route(State(ctx): State<Ctx>) -> ApiResult<Json<Value>> {
    let missing = || ApiError::not_found("No trees imported yet.");
    let g = load_grid(&ctx).await?.ok_or_else(missing)?;
    Ok(Json(trees::standing(&ctx, &g).await?.ok_or_else(missing)?))
}

/// The satellite days `layers/ndvi?date=` can show, oldest first.
async fn passes_route(State(ctx): State<Ctx>) -> ApiResult<Json<Value>> {
    let days: Vec<(String, f64)> = sqlx::query_as("SELECT date, clear FROM land_scenes WHERE clear > 0 ORDER BY date").fetch_all(ctx.db()).await?;
    Ok(Json(days.into_iter().map(|(date, clear)| json!({ "date": date, "clear": crate::calc::round(clear, 2) })).collect()))
}

const LAYERS: [&str; 10] = ["elevation", "slope", "aspect", "wetness", "soil", "flood", "ndvi", "grass", "grass_green", "leaves"];

/// One of [`LAYERS`]. `ndvi` (`?date=`, the latest without it), `grass`, `grass_green` and `leaves` (`?date=`, today without it) are of a day.
async fn layer_route(State(ctx): State<Ctx>, Path(name): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Json<Value>> {
    if !LAYERS.contains(&name.as_str()) {
        return Err(ApiError::not_found(format!("No such layer. Use one of {}.", LAYERS.join(", "))));
    }
    let missing = || ApiError::not_found(format!("No {name} imported yet."));
    let g = load_grid(&ctx).await?.ok_or_else(missing)?;
    let (values, meta) = if name == "ndvi" {
        let date = match q.get("date") {
            Some(d) => d.clone(),
            None => sqlx::query_scalar("SELECT date FROM land_scenes WHERE clear > 0 ORDER BY date DESC LIMIT 1")
                .fetch_optional(ctx.db())
                .await?
                .ok_or_else(missing)?,
        };
        (scene(&ctx, &g, &date).await?.ok_or_else(|| ApiError::not_found(format!("No clear satellite pass on {date}.")))?, json!({ "date": date }))
    } else if name == "leaves" {
        let date = match q.get("date") {
            Some(d) => d.parse().map_err(|_| ApiError::bad_request("date must be YYYY-MM-DD."))?,
            None => time::now().date_naive(),
        };
        (trees::leaves(&ctx, &g, date).await?, json!({ "date": date }))
    } else if let (true, Some(date)) = (name.starts_with("grass"), q.get("date")) {
        (grass::frame(&ctx, &g, &name, date).await?.ok_or_else(|| ApiError::not_found(format!("No grass estimate for {date}.")))?, json!({ "date": date }))
    } else if name == "grass" {
        let (v, _) = layer(&ctx, &g, &name).await?.ok_or_else(missing)?;
        (v, grass::about(&ctx).await?.unwrap_or_default())
    } else {
        layer(&ctx, &g, &name).await?.ok_or_else(missing)?
    };
    // NaN is JSON null: unknown.
    let values: Vec<Option<f64>> = values.iter().map(|v| (!v.is_nan()).then(|| crate::calc::round(f64::from(*v), 3))).collect();
    Ok(Json(json!({ "name": name, "meta": meta, "bbox": g.bbox(), "cell_m": g.cell_m, "nx": g.nx, "ny": g.ny, "values": values })))
}

pub fn tool() -> ToolSpec {
    ToolSpec {
        name: "describe_land",
        description: "What the farm's imported land data says about a paddock or any shape on the farm, such as a strip you are thinking of: elevation, slope, which way it faces, low ground that gathers water, soils with drainage and yearly growth, FEMA flood zones, satellite greenness (latest, the last 90 days, and usual for the time of year), and the standing grass a model estimates: kg/ha now, over the residual, growing, eaten this week, and day by day from 90 days ago to a week ahead. Compare candidate shapes by calling it for each. Greenness is not grass height, and a measured height beats the model.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "paddock_id": { "type": "string", "description": "A paddock. Give this or geometry." },
                "geometry": { "type": "object", "description": "GeoJSON Polygon, [longitude, latitude]." }
            },
            "required": [],
            "additionalProperties": false
        }),
        read: true,
        brain: false,
        min_role: Role::Viewer,
        run: ToolSpec::run_fn(|c: ToolCall| async move {
            let paddock = c.args.get("paddock_id").and_then(Value::as_str).filter(|p| !p.is_empty());
            describe_one(&c.ctx, paddock, c.args.get("geometry").filter(|g| !g.is_null()).cloned()).await
        }),
    }
}
