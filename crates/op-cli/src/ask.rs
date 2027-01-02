//! `openpasture land`, `research` and `alexandria`: what agents and people at
//! a prompt use to read the land library and ask Alexandria more. All of it
//! goes through the running server, so it has the farm's key, its daily limit
//! and its record of who asked what. Prints JSON.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use serde_json::{Value, json};

/// How long `--fetch` waits for the last source.
const PATIENCE: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_secs(2);

#[derive(Args)]
#[group(skip)]
pub struct Land {
    /// A paddock, by name or id. Default: the whole farm.
    #[arg(long)]
    paddock: Option<String>,
    /// A past day, YYYY-MM-DD. Default: now.
    #[arg(long)]
    date: Option<String>,
    /// Only this layer: alerts, weather, drought, place, climate, photos or records. Repeat for more.
    #[arg(long = "layer", value_name = "LAYER")]
    layers: Vec<String>,
    /// All of this kind of record, as `records` names it (crops, old_maps); with --fetch, look up these
    /// and not the usual ones. Repeat for more.
    #[arg(long = "kind", value_name = "KIND")]
    kinds: Vec<String>,
    /// Ask Alexandria for what is missing first, and wait for it. Spends Firecrawl credits.
    #[arg(long)]
    fetch: bool,
    /// With --fetch: ask again for what changes, though it is fresh.
    #[arg(long, requires = "fetch")]
    again: bool,
    /// Include every week of drought and every year of rain.
    #[arg(long)]
    series: bool,
}

#[derive(Subcommand)]
pub enum Alexandria {
    /// The farm's key, daily limit, and credits spent.
    Status,
    /// Search the catalogue in plain words. Free.
    Find {
        /// What you need to know, e.g. tall fescue toxicity in cattle.
        words: Vec<String>,
        /// Only this provider's tools.
        #[arg(long)]
        provider: Option<String>,
        /// Only this category's, e.g. government/weather-climate.
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// One tool's options, answer and an example. Free.
    Show {
        /// provider/capability, e.g. droughtmonitor-unl-edu/drought/drought_current.
        tool: String,
    },
    /// Ask one tool. Spends Firecrawl credits, within the farm's daily limit.
    Call {
        /// provider/capability, as find lists them.
        tool: String,
        /// Its options as JSON, or @file.
        #[arg(long, default_value = "{}")]
        options: String,
        /// Ask again although the answer is under 12 hours old.
        #[arg(long)]
        again: bool,
    },
    /// What was asked, by whom, and what it cost.
    Log {
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
}

/// The running server, as its owner.
struct Server {
    url: String,
    token: String,
    http: op_core::net::HttpClient,
}

impl Server {
    async fn of(data_dir: &Path) -> anyhow::Result<Self> {
        let url = op_core::instance::running(data_dir)
            .and_then(|s| s.url)
            .with_context(|| format!("no openpasture server is running for {}. Start it with openpasture serve.", data_dir.display()))?;
        let token = op_core::settings::read_stored(data_dir).await?.context("the server has no settings yet")?.server.app_token;
        let http = op_core::net::client_builder().no_proxy().timeout(Duration::from_secs(600)).build()?;
        Ok(Self { url: url.trim_end_matches('/').to_owned(), token, http })
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> anyhow::Result<Value> {
        said(self.http.get(format!("{}{path}", self.url)).query(query).bearer_auth(&self.token).send().await?).await
    }

    async fn post(&self, path: &str, body: &Value) -> anyhow::Result<Value> {
        said(self.http.post(format!("{}{path}", self.url)).json(body).bearer_auth(&self.token).send().await?).await
    }
}

/// The answer, or the server's own words on why not.
async fn said(res: op_core::net::HttpResponse) -> anyhow::Result<Value> {
    let status = res.status();
    let v: Value = serde_json::from_slice(&res.bytes().await?).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(v);
    }
    bail!("{}", refusal(&v).unwrap_or_else(|| format!("the server answered {status}")))
}

fn refusal(v: &Value) -> Option<String> {
    let mut said = v["error"].as_str().or(v["message"].as_str())?.to_owned();
    if let Some(code) = v["code"].as_str() {
        said = format!("{code}: {said}");
    }
    if let Some(url) = v["action_url"].as_str().or(v["url"].as_str()) {
        said = format!("{said}\nSomeone on the account settles it here: {url}");
    }
    Some(said)
}

fn print(v: &Value) -> anyhow::Result<()> {
    match writeln!(std::io::stdout(), "{}", serde_json::to_string_pretty(v)?) {
        // Whoever reads it has enough (`| head`).
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        done => Ok(done?),
    }
}

pub async fn land(data_dir: PathBuf, mut l: Land) -> anyhow::Result<()> {
    if l.layers.is_empty() && !l.kinds.is_empty() {
        l.layers.push("records".into());
    }
    let s = Server::of(&data_dir).await?;
    let mut query = vec![("brief", (!l.series).to_string())];
    query.extend(l.paddock.clone().map(|p| ("paddock_id", p)));
    query.extend(l.date.clone().map(|d| ("date", d)));
    query.extend((!l.layers.is_empty()).then(|| ("layers", l.layers.join(","))));
    query.extend((!l.kinds.is_empty()).then(|| ("kinds", l.kinds.join(","))));
    if l.fetch {
        let mut v =
            s.post("/api/library/land", &json!({ "paddock_id": l.paddock, "date": l.date, "layers": l.layers, "kinds": l.kinds, "again": l.again })).await?;
        let until = std::time::Instant::now() + PATIENCE;
        while v["asking"] == true && std::time::Instant::now() < until {
            tokio::time::sleep(POLL).await;
            v = s.get("/api/library/land", &query).await?;
        }
        if let Some(why) = refusal(&v["refused"]) {
            eprintln!("Not everything was asked for: {why}");
        }
    }
    print(&s.get("/api/library/land", &query).await?)
}

pub async fn research(data_dir: PathBuf, words: &[String]) -> anyhow::Result<()> {
    print(&Server::of(&data_dir).await?.post("/api/library/research", &json!({ "q": words.join(" ") })).await?)
}

/// `provider/capability`; a capability has slashes of its own.
fn tool(s: &str) -> anyhow::Result<(&str, &str)> {
    s.split_once('/')
        .filter(|(p, c)| !p.is_empty() && !c.is_empty())
        .with_context(|| format!("{s} isn't provider/capability, as openpasture alexandria find lists them"))
}

fn options(text: &str) -> anyhow::Result<Value> {
    let text = match text.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?,
        None => text.to_owned(),
    };
    let v: Value = serde_json::from_str(&text).context("--options isn't JSON")?;
    if !v.is_object() {
        bail!("--options must be a JSON object");
    }
    Ok(v)
}

pub async fn alexandria(data_dir: PathBuf, command: Alexandria) -> anyhow::Result<()> {
    let s = Server::of(&data_dir).await?;
    let v = match command {
        Alexandria::Status => s.get("/api/alexandria", &[]).await?,
        Alexandria::Find { words, provider, category, limit } => {
            let mut q = vec![("limit", limit.to_string())];
            q.extend((!words.is_empty()).then(|| ("q", words.join(" "))));
            q.extend(provider.map(|p| ("provider", p)));
            q.extend(category.map(|c| ("category", c)));
            s.get("/api/alexandria/find", &q).await?
        }
        Alexandria::Show { tool: name } => {
            let (p, c) = tool(&name)?;
            s.get("/api/alexandria/find", &[("provider", p.to_owned()), ("capability", c.to_owned())]).await?
        }
        Alexandria::Call { tool: name, options: o, again } => {
            let (p, c) = tool(&name)?;
            s.post("/api/alexandria/call", &json!({ "provider": p, "capability": c, "options": options(&o)?, "again": again })).await?
        }
        Alexandria::Log { limit } => s.get("/api/alexandria/calls", &[("limit", limit.to_string())]).await?,
    };
    print(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_is_its_provider_and_the_rest() {
        assert_eq!(tool("firecrawl/place/history").unwrap(), ("firecrawl", "place/history"));
        assert!(tool("firecrawl").is_err() && tool("/x").is_err());
    }

    #[test]
    fn options_are_an_object_or_a_file_with_one() {
        assert_eq!(options(r#"{"year":2012}"#).unwrap(), json!({ "year": 2012 }));
        assert!(options("[1]").is_err() && options("year=2012").is_err() && options("@/no/such/file").is_err());
        let dir = std::env::temp_dir().join(format!("op-cli-options-{}", std::process::id()));
        std::fs::write(&dir, "{\"a\":1}\n").unwrap();
        let read = options(&format!("@{}", dir.display()));
        std::fs::remove_file(&dir).unwrap();
        assert_eq!(read.unwrap(), json!({ "a": 1 }));
    }

    #[test]
    fn a_refusal_says_why_and_where_it_is_settled() {
        let v = json!({ "error": "This source has terms.", "code": "terms", "action_url": "https://x.dev/t" });
        assert_eq!(refusal(&v).unwrap(), "terms: This source has terms.\nSomeone on the account settles it here: https://x.dev/t");
        assert_eq!(refusal(&Value::Null), None);
    }
}
