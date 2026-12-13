#[path = "csv_for_work_input/mod.rs"]
mod input;
#[path = "csv_for_output/mod.rs"]
mod output;
#[path = "sqlite_database_for_running/mod.rs"]
mod sqlite;

use crate::Result;
pub use sqlite::Store;
pub(crate) const COMMENTS_CLOSED: &str = "UP主已关闭评论区";
use std::{fs::File, path::Path};

const FIELDS: usize = 14;
const VIDEO_COLUMNS: &str = "uid,title,published,tags,author,description,views,likes,favorites,shares,replies,coins,comments,related";
const STAGES: [&[usize]; 4] = [&[0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11], &[3], &[12], &[13]];

fn header() -> Result<csv::StringRecord> {
    Ok(
        csv::Reader::from_reader(include_bytes!("../架构/表1.csv").as_slice())
            .headers()?
            .clone(),
    )
}

fn valid(field: usize, value: &str) -> bool {
    let s = value.trim();
    if s.is_empty()
        || s.starts_with("HTTP ")
        || matches!(s, "无返回码" | "无响应" | "无时间信息" | "不采集" | "超时")
        || s.parse::<i64>().is_ok_and(|n| n < 0)
    {
        return false;
    }
    match field {
        0 => s.parse::<u64>().is_ok_and(|n| n > 0),
        2 => {
            chrono::NaiveDateTime::parse_from_str(s, "%Y/%m/%d/%H/%M/%S").is_ok()
                || s.parse::<u64>().is_ok_and(|n| n > 0)
        }
        6..=11 => s.parse::<u64>().is_ok(),
        3 | 13 => s == "0" || (s.starts_with('(') && s.ends_with(')')),
        12 => s == "0" || s == COMMENTS_CLOSED || (s.starts_with('[') && s.ends_with(']')),
        _ => true,
    }
}

fn size(field: usize, s: &str) -> usize {
    match field {
        0 | 2 | 6..=11 => 1,
        3 | 13 => {
            let mut quoted = false;
            s.chars()
                .filter(|&c| {
                    if c == '#' {
                        quoted = !quoted;
                    }
                    c == '(' && !quoted
                })
                .count()
        }
        5 if s == "0" => 0,
        _ => s.chars().count(),
    }
}

fn merge(field: usize, old: &mut String, new: &str) -> bool {
    if old == new {
        return false;
    }
    let replace = if valid(field, new) {
        !valid(field, old) || field == 12 || size(field, new) >= size(field, old)
    } else {
        old.is_empty() && !new.trim().is_empty()
    };
    if replace {
        *old = new.to_owned();
    }
    replace
}

fn pending(fields: &[String]) -> u8 {
    STAGES.iter().enumerate().fold(0, |mask, (stage, indexes)| {
        mask | (u8::from(indexes.iter().any(|&i| !valid(i, &fields[i]))) << stage)
    })
}

fn publish<T>(path: &Path, produce: impl FnOnce(&mut File) -> Result<T>) -> Result<T> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut part = tempfile::NamedTempFile::new_in(parent)?;
    let result = produce(part.as_file_mut())?;
    part.as_file().sync_all()?;
    part.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(result)
}
