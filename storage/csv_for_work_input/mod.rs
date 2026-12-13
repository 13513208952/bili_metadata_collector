use super::{FIELDS, Store, VIDEO_COLUMNS, header, merge, pending};
use crate::Result;
use rusqlite::{OptionalExtension, params_from_iter, types::Value};
use std::path::Path;

impl Store {
    pub fn import(&mut self, path: &Path) -> Result<String> {
        let mut input = csv::Reader::from_path(path)?;
        if input.headers()? != &header()? {
            return Err("CSV 表头或列顺序与表1.csv 不匹配".into());
        }
        let tx = self.db.transaction()?;
        let mut added = 0;
        let mut existing = 0;
        let mut changed = 0;
        {
            let mut select = tx.prepare(&format!(
                "SELECT validity,{VIDEO_COLUMNS} FROM video WHERE av=?"
            ))?;
            let mut upsert = tx.prepare(&format!(
                "INSERT OR REPLACE INTO video(av,validity,mask,{VIDEO_COLUMNS},queue_position) VALUES({},COALESCE((SELECT queue_position FROM video WHERE av=?1),0))",
                ["?"; FIELDS + 3].join(",")
            ))?;
            for (index, record) in input.records().enumerate() {
                let record = record?;
                let aid = record[0]
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("第 {} 条记录的 AV 无效", index + 1))?;
                let old = select
                    .query_row([aid], |row| {
                        let fields = (0..FIELDS)
                            .map(|i| row.get::<_, String>(i + 1))
                            .collect::<rusqlite::Result<Vec<_>>>()?;
                        Ok((row.get::<_, String>(0)?, fields))
                    })
                    .optional()?;
                let mut fields = old
                    .as_ref()
                    .map(|(_, f)| f.clone())
                    .unwrap_or_else(|| vec![String::new(); FIELDS]);
                let mut dirty = false;
                const REPLIES: usize = 10;
                const COMMENTS: usize = 12;
                for (i, new) in record.iter().skip(2).enumerate() {
                    if i != REPLIES {
                        dirty |= merge(i, &mut fields[i], new);
                    }
                }
                let replies = if fields[COMMENTS].trim() == super::COMMENTS_CLOSED {
                    "0"
                } else {
                    &record[REPLIES + 2]
                };
                dirty |= merge(REPLIES, &mut fields[REPLIES], replies);
                let old_validity = old
                    .as_ref()
                    .map(|(validity, _)| validity.as_str())
                    .unwrap_or("");
                let incoming = record[1].trim();
                let validity = if incoming.is_empty()
                    || old_validity
                        .strip_prefix("疑似")
                        .is_some_and(|code| code.parse::<i64>().is_ok())
                {
                    old_validity
                } else {
                    incoming
                };
                if let Some((old_validity, _)) = &old {
                    existing += 1;
                    dirty |= old_validity != validity;
                    changed += u64::from(dirty);
                } else {
                    added += 1;
                    dirty = true;
                }
                if dirty {
                    let mut args = vec![
                        Value::Integer(aid),
                        Value::Text(validity.to_owned()),
                        Value::Integer(i64::from(pending(&fields))),
                    ];
                    args.extend(fields.into_iter().map(Value::Text));
                    upsert.execute(params_from_iter(args))?;
                }
            }
        }
        tx.commit()?;
        self.refresh_progress()?;
        Ok(format!(
            "新增 {added}，已有 AV {existing}（更新 {changed}，未改动 {}）",
            existing - changed
        ))
    }
}
