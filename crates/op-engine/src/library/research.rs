//! What universities and journals have written on a question: extension
//! guides and papers, from the few sources worth asking every time. Agents
//! find others in the catalogue.

use op_core::{Actor, Ctx};
use serde_json::{Value, json};

use crate::alexandria::{self, Call, Failure, Service, Want};

/// An answer is good for this long: guides change slowly.
const FRESH: chrono::Duration = chrono::Duration::days(30);
const EACH: i64 = 8;
/// What the papers' sources may cost together.
const PAPERS_CREDITS: i64 = 10;
const MOST_SUMMARY: usize = 400;

fn wants(q: &str) -> Vec<Want> {
    let want = |provider: &str, capability: &str, options: Value, credits: i64| Want {
        call: Call::new(provider, capability, options),
        fresh_for: Some(FRESH),
        credits,
        keep: false,
    };
    vec![
        want("psu-edu", "university/search_extension_guides", json!({ "query": q, "limit": EACH }), 1),
        want("wisc-edu", "university/search_extension", json!({ "query": q, "limit": EACH }), 1),
        want(
            "firecrawl",
            "research/consensus",
            json!({ "query": q, "limit": EACH, "max_credits": PAPERS_CREDITS, "include_clinical_trials": false }),
            PAPERS_CREDITS,
        ),
    ]
}

/// `{ guides, papers, credits, failed }`; `Err` when every source failed.
pub async fn search(ctx: &Ctx, s: &Service, by: &Actor, q: &str) -> anyhow::Result<Result<Value, Failure>> {
    let answers = alexandria::run(ctx, s, by, &wants(q), false).await?;
    if answers.iter().all(Result::is_err) {
        return Ok(Err(answers.into_iter().find_map(Result::err).unwrap_or_else(|| Failure::new("error", "Nothing answered."))));
    }
    let credits: i64 = answers.iter().flatten().map(|a| a.credits).sum();
    let names = ["Penn State Extension", "University of Wisconsin Extension", "Research papers"];
    let failed: Vec<&str> = answers.iter().zip(names).filter(|(a, _)| a.is_err()).map(|(_, n)| n).collect();
    let data = |i: usize| answers[i].as_ref().map(|a| a.data.clone()).unwrap_or_default();
    let mut guides = items(&data(0)["items"], names[0]);
    // Turn about, so neither university is buried under the other.
    let other = items(&data(1)["posts"], names[1]);
    for (i, g) in other.into_iter().enumerate() {
        guides.insert((2 * i + 1).min(guides.len()), g);
    }
    Ok(Ok(json!({ "guides": guides, "papers": items(&data(2)["papers"], "Paper"), "credits": credits, "failed": failed })))
}

/// `{ title, summary, url, from, year }` of a source's rows, whatever it calls
/// them. A row without a title or a web address is left out.
fn items(rows: &Value, from: &str) -> Vec<Value> {
    let text = |v: &Value, keys: &[&str]| keys.iter().find_map(|k| v[*k].as_str()).map(plain).filter(|t| !t.is_empty());
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let url = ["url", "open_access_url", "link", "landing_page_url"]
                .iter()
                .find_map(|k| r[*k].as_str())
                .map(str::to_owned)
                .or_else(|| r["doi"].as_str().map(|d| format!("https://doi.org/{}", d.trim_start_matches("https://doi.org/"))))
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))?;
            let when =
                ["published_at", "publication_date", "date", "modified_at"].iter().find_map(|k| r[*k].as_str()).and_then(|d| d.get(..4)?.parse::<i64>().ok());
            Some(json!({
                "title": text(r, &["title", "name"])?,
                "summary": text(r, &["summary", "excerpt", "tldr", "abstract"]).map(|t| t.chars().take(MOST_SUMMARY).collect::<String>()),
                "url": url,
                "from": text(r, &["journal", "venue"]).unwrap_or_else(|| from.to_owned()),
                "year": r["year"].as_i64().or(when),
            }))
        })
        .collect()
}

/// Without tags and the commonest entities: some excerpts are HTML.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    for (e, c) in [("&nbsp;", " "), ("&#8217;", "'"), ("&#8211;", "-"), ("&hellip;", "..."), ("&#8230;", "..."), ("&quot;", "\""), ("&amp;", "&")] {
        out = out.replace(e, c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_read_whatever_their_source_calls_them() {
        let guides = json!([{ "name": "Soil Testing", "summary": "How to.", "url": "https://extension.psu.edu/soil-testing", "sku": "ART-3509" }, { "name": "No address" }]);
        let got = items(&guides, "Penn State Extension");
        assert_eq!(got.len(), 1);
        assert_eq!((got[0]["title"].as_str(), got[0]["from"].as_str()), (Some("Soil Testing"), Some("Penn State Extension")));
        let posts = json!([{ "title": "Frost seeding &amp; clover", "excerpt": "<p>Seed in  March&hellip;</p>", "url": "https://extension.wisc.edu/x", "published_at": "2024-02-01T00:00:00" }]);
        let got = &items(&posts, "W")[0];
        assert_eq!(
            (got["title"].as_str(), got["summary"].as_str(), got["year"].as_i64()),
            (Some("Frost seeding & clover"), Some("Seed in March..."), Some(2024))
        );
        let papers = json!([{ "title": "T", "doi": "10.1/x", "year": 2019, "journal": "J. Anim. Sci." }, { "title": "Bad", "url": "javascript:x" }]);
        let got = items(&papers, "Paper");
        assert_eq!(got.len(), 1);
        assert_eq!((got[0]["url"].as_str(), got[0]["from"].as_str()), (Some("https://doi.org/10.1/x"), Some("J. Anim. Sci.")));
    }
}
