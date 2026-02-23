use std::collections::HashMap;

use anyhow::{anyhow, bail, Context};
use chrono::Weekday;
use regex::Regex;
use reqwest::Client;


#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ContentItem {
    pub key: String,
    pub file: String,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub struct DaySchedule {
    pub b1: Vec<Option<String>>, // len 24
    pub b2: Vec<Option<String>>, // len 24
}

#[derive(Debug, Clone)]
pub struct WeekSchedule {
    pub contents: HashMap<String, ContentItem>,
    pub days: HashMap<Weekday, DaySchedule>,
}

pub async fn fetch_week_schedule(client: &Client, base_url: &str) -> anyhow::Result<WeekSchedule> {
    let base = base_url.trim_end_matches('/');

    let list_url = format!("{base}/js/list.js");
    let list_text = fetch_text(client, &list_url).await?;
    let contents = parse_list_js(&list_text).context("parse list.js")?;

    let mut days = HashMap::new();
    for (weekday, filename, prefix) in [
        (Weekday::Mon, "monday-3.js", "mon"),
        (Weekday::Tue, "tuesday-3.js", "tue"),
        (Weekday::Wed, "wednesday-3.js", "wed"),
        (Weekday::Thu, "thursday-3.js", "thu"),
        (Weekday::Fri, "friday-3.js", "fri"),
        (Weekday::Sat, "saturday-3.js", "sat"),
        (Weekday::Sun, "sunday-3.js", "sun"),
    ] {
        let url = format!("{base}/js/{filename}");
        let text = fetch_text(client, &url).await?;
        let schedule = parse_day_js(&text, prefix)
            .with_context(|| format!("parse {filename} ({prefix}_..)") )?;
        days.insert(weekday, schedule);
    }

    Ok(WeekSchedule { contents, days })
}

async fn fetch_text(client: &Client, url: &str) -> anyhow::Result<String> {
    let res = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("GET {url}"))?
        .error_for_status()
        .with_context(|| format!("GET {url}: non-success status"))?;
    Ok(res.text().await.context("read response body")?)
}

pub fn parse_list_js(input: &str) -> anyhow::Result<HashMap<String, ContentItem>> {
    let re = Regex::new(
        r#"var\s+([A-Z0-9_]+)\s*=\s*\{\s*file:\"((?:\\.|[^\"])*)\",\s*title:\"((?:\\.|[^\"])*)\",\s*description:\"((?:\\.|[^\"])*)\"\s*\};"#,
    )
    .context("compile regex")?;

    let mut map = HashMap::new();
    for cap in re.captures_iter(input) {
        let key = cap[1].to_string();
        let file = unescape_js_string(&cap[2]).context("unescape file")?;
        let title = unescape_js_string(&cap[3]).context("unescape title")?;
        let description = unescape_js_string(&cap[4]).context("unescape description")?;
        map.insert(
            key.clone(),
            ContentItem {
                key,
                file,
                title,
                description,
            },
        );
    }

    if map.is_empty() {
        bail!("parsed 0 items from list.js (format may have changed)");
    }

    Ok(map)
}

pub fn parse_day_js(input: &str, prefix: &str) -> anyhow::Result<DaySchedule> {
    let re = Regex::new(
        r#"var\s+([a-z]{3})_(\d{2})_b([12])\s*=\s*([A-Za-z0-9_]+|\"\")\s*;"#,
    )
    .context("compile regex")?;

    let mut b1 = vec![None; 24];
    let mut b2 = vec![None; 24];

    for cap in re.captures_iter(input) {
        if &cap[1] != prefix {
            continue;
        }
        let hour: usize = cap[2].parse().context("parse hour")?;
        if hour > 23 {
            continue;
        }
        let bank = &cap[3];
        let raw_val = &cap[4];
        let val = if raw_val == "\"\"" {
            None
        } else {
            Some(raw_val.to_string())
        };
        match bank {
            "1" => b1[hour] = val,
            "2" => b2[hour] = val,
            _ => {}
        }
    }

    if b1.iter().all(|v| v.is_none()) {
        bail!("parsed no b1 entries for prefix '{prefix}'");
    }

    Ok(DaySchedule { b1, b2 })
}

fn unescape_js_string(s: &str) -> anyhow::Result<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }

        let esc = chars
            .next()
            .ok_or_else(|| anyhow!("dangling escape in JS string"))?;
        match esc {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'u' => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    hex.push(
                        chars
                            .next()
                            .ok_or_else(|| anyhow!("short \\u escape"))?,
                    );
                }
                let cp = u32::from_str_radix(&hex, 16)
                    .with_context(|| format!("invalid \\u escape: {hex}"))?;
                let ch = char::from_u32(cp).ok_or_else(|| anyhow!("invalid codepoint {cp}"))?;
                out.push(ch);
            }
            'x' => {
                let mut hex = String::with_capacity(2);
                for _ in 0..2 {
                    hex.push(
                        chars
                            .next()
                            .ok_or_else(|| anyhow!("short \\x escape"))?,
                    );
                }
                let cp = u32::from_str_radix(&hex, 16)
                    .with_context(|| format!("invalid \\x escape: {hex}"))?;
                let ch = char::from_u32(cp).ok_or_else(|| anyhow!("invalid codepoint {cp}"))?;
                out.push(ch);
            }
            other => out.push(other),
        }
    }

    Ok(out)
}
