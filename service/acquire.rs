use chrono::{DateTime, FixedOffset};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::HashSet,
    time::{Duration, SystemTime},
};

pub struct Failure {
    pub reason: String,
    pub retry_after: Duration,
    pub throttled: bool,
    pub unavailable_code: Option<i64>,
}
impl Failure {
    pub fn new(reason: impl ToString) -> Self {
        Self {
            reason: reason.to_string(),
            retry_after: Duration::ZERO,
            throttled: false,
            unavailable_code: None,
        }
    }
    pub(super) fn http(status: reqwest::StatusCode, retry_after: Duration) -> Self {
        Self {
            reason: format!("HTTP {}", status.as_u16()),
            retry_after,
            throttled: matches!(status.as_u16(), 412 | 429),
            unavailable_code: None,
        }
    }

    pub(super) fn business(code: i64, retry_after: Duration) -> Self {
        Self {
            reason: format!("业务状态码 {code}"),
            retry_after,
            throttled: matches!(code, -352 | -799 | -412),
            unavailable_code: None,
        }
    }
}

pub async fn fetch(client: &Client, aid: i64, stage: u8) -> Result<Vec<String>, Failure> {
    let path = match stage {
        0 => format!("web-interface/view?aid={aid}"),
        1 => format!("tag/archive/tags?aid={aid}"),
        2 => format!("v2/reply?type=1&oid={aid}&sort=2&pn=1"),
        3 => format!("web-interface/archive/related?aid={aid}"),
        _ => return Err(Failure::new("未知阶段")),
    };
    let response = client
        .get(format!("https://api.bilibili.com/x/{path}"))
        .send()
        .await
        .map_err(Failure::new)?;
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| {
            s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
                httpdate::parse_http_date(s)
                    .ok()?
                    .duration_since(SystemTime::now())
                    .ok()
            })
        })
        .unwrap_or_default();
    if !response.status().is_success() {
        return Err(Failure::http(response.status(), retry_after));
    }
    let result = async {
        let packet: Value = response.json().await.map_err(Failure::new)?;
        match packet["code"].as_i64() {
            Some(0) => shape(stage, aid, &packet["data"])
                .ok_or_else(|| Failure::new("响应字段无效或与当前 AV 不符")),
            Some(12061) if stage == 2 => Ok(vec![crate::storage::COMMENTS_CLOSED.into()]),
            Some(code @ (-404 | 62002 | 62004 | 62012)) if stage == 0 => {
                let mut failure = Failure::business(code, retry_after);
                failure.unavailable_code = Some(code);
                Err(failure)
            }
            Some(code) => Err(Failure::business(code, retry_after)),
            None => Err(Failure::new("无返回码")),
        }
    }
    .await;
    result.map_err(|mut error| {
        error.retry_after = retry_after;
        error
    })
}

fn date(v: &Value) -> Option<String> {
    Some(
        DateTime::from_timestamp(v.as_i64().filter(|&n| n > 0)?, 0)?
            .with_timezone(&FixedOffset::east_opt(28800)?)
            .format("%Y/%m/%d/%H/%M/%S")
            .to_string(),
    )
}
fn escape(s: &str) -> String {
    if s.contains(['(', ')', '[', ']', '#', '\n', '\r', '|']) {
        format!("#{}#", s.replace('#', "##"))
    } else {
        s.to_owned()
    }
}
fn list(values: impl IntoIterator<Item = String>) -> String {
    let out = values
        .into_iter()
        .enumerate()
        .map(|(i, s)| format!("({}|{s})", i + 1))
        .collect::<String>();
    if out.is_empty() { "0".into() } else { out }
}
fn shape(stage: u8, aid: i64, data: &Value) -> Option<Vec<String>> {
    match stage {
        0 if data["aid"].as_i64() == Some(aid) => {
            let desc = data["desc"].as_str()?;
            let mut values = vec![
                data["owner"]["mid"].as_u64()?.to_string(),
                data["title"].as_str()?.into(),
                date(&data["pubdate"])?,
                data["owner"]["name"].as_str()?.into(),
                if desc.is_empty() {
                    "0".into()
                } else {
                    desc.into()
                },
            ];
            for field in ["view", "like", "favorite", "share", "reply", "coin"] {
                values.push(data["stat"][field].as_u64()?.to_string());
            }
            Some(values)
        }
        1 => Some(vec![list(
            data.as_array()?
                .iter()
                .map(|r| r["tag_name"].as_str().map(escape))
                .collect::<Option<Vec<_>>>()?,
        )]),
        2 if data["page"]["num"].as_i64() == Some(1) => {
            if data.get("replies").is_none() && data["page"]["count"].as_u64() != Some(0) {
                return None;
            }
            let mut seen = HashSet::new();
            let mut out = String::new();
            let entries = data["top"]
                .get("upper")
                .into_iter()
                .chain(data["top"].get("admin"))
                .chain(data["top_reply"].as_array().into_iter().flatten())
                .chain(data["replies"].as_array().into_iter().flatten());
            for r in entries.filter(|v| !v.is_null()) {
                if r["oid"].as_i64() != Some(aid) {
                    return None;
                }
                if seen.insert(r["rpid"].as_i64()?) {
                    let body = escape(r["content"]["message"].as_str()?);
                    let user = escape(r["member"]["uname"].as_str()?);
                    let lv = r["member"]["level_info"]["current_level"]
                        .as_i64()
                        .map_or_else(|| "无返回码".into(), |n| n.to_string());
                    let time = date(&r["ctime"]).unwrap_or_else(|| "无时间信息".into());
                    let uid = r["mid"].as_u64()?;
                    out.push_str(&format!(
                        "[({})({body})({user})({lv})({time})({uid})]",
                        seen.len()
                    ));
                }
            }
            Some(vec![if out.is_empty() { "0".into() } else { out }])
        }
        3 => {
            let mut seen = HashSet::new();
            let ids = data
                .as_array()?
                .iter()
                .map(|r| r["aid"].as_i64())
                .collect::<Option<Vec<_>>>()?;
            Some(vec![list(
                ids.into_iter()
                    .filter(|&a| a > 0 && seen.insert(a))
                    .map(|n| n.to_string()),
            )])
        }
        _ => None,
    }
}
