use super::{STAGES, VIDEO_COLUMNS, publish, valid};
use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter, types::Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const APP_ID: i64 = 0x42494c49;
const SCHEMA: &str = "PRAGMA application_id=0x42494c49; PRAGMA user_version=1;
CREATE TABLE IF NOT EXISTS video(av INTEGER PRIMARY KEY CHECK(av>0),validity TEXT NOT NULL,mask INTEGER NOT NULL CHECK(mask BETWEEN 0 AND 15),
uid TEXT NOT NULL,title TEXT NOT NULL,published TEXT NOT NULL,tags TEXT NOT NULL,author TEXT NOT NULL,description TEXT NOT NULL,
views TEXT NOT NULL,likes TEXT NOT NULL,favorites TEXT NOT NULL,shares TEXT NOT NULL,replies TEXT NOT NULL,coins TEXT NOT NULL,comments TEXT NOT NULL,related TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS pending_video ON video(av DESC) WHERE validity IN ('','确认有效') AND mask<>0;
CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1),json TEXT NOT NULL);";

pub struct Store {
    pub(super) db: Connection,
    root: PathBuf,
    progress: (u64, u64),
}

impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("collector.sqlite");
        let new = !path.exists();
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        if new
            || db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                r.get::<_, u64>(0)
            })? == 0
        {
            db.execute_batch(SCHEMA)?;
        } else {
            validate(&db, false)?;
        }
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        let progress = progress(&db)?;
        Ok(Self {
            db,
            root: root.to_owned(),
            progress,
        })
    }

    pub fn options(&self) -> Result<(u8, [u64; 5])> {
        let value: Option<String> = self
            .db
            .query_row("SELECT json FROM settings WHERE id=1", [], |r| r.get(0))
            .optional()?;
        Ok(value
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or((1, [60, 120, 240, 480, 600])))
    }
    pub fn set_options(&mut self, threads: u8, wait: [u64; 5]) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO settings VALUES(1,?)",
            [serde_json::to_string(&(threads, wait))?],
        )?;
        Ok(())
    }
    pub fn counts(&self) -> Result<(u64, u64)> {
        Ok(self.progress)
    }
    pub(super) fn refresh_progress(&mut self) -> Result<()> {
        self.progress = progress(&self.db)?;
        Ok(())
    }
    pub fn next(&self, excluded: &[i64]) -> Result<Option<(i64, u8)>> {
        let mut stmt = self.db.prepare_cached("SELECT av,mask FROM video WHERE validity IN ('','确认有效') AND mask<>0 ORDER BY av DESC LIMIT 11")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let av: i64 = r.get(0)?;
            if !excluded.contains(&av) {
                return Ok(Some((av, r.get::<_, u8>(1)?.trailing_zeros() as u8)));
            }
        }
        Ok(None)
    }
    pub fn complete(&mut self, aid: i64, stage: u8, values: &[String]) -> Result<()> {
        let indices = STAGES[usize::from(stage)];
        if indices.len() != values.len() || indices.iter().zip(values).any(|(&i, v)| !valid(i, v)) {
            return Err("采集响应包含缺失或无效字段".into());
        }
        let flags = 1u8 << stage;
        let columns: Vec<_> = VIDEO_COLUMNS.split(',').collect();
        let selected: Vec<_> = indices.iter().map(|&i| columns[i]).collect();
        let tx = self.db.transaction()?;
        let row = tx.query_row(
            &format!("SELECT mask,{} FROM video WHERE av=? AND validity IN ('','确认有效') AND (mask & ?)!=0", selected.join(",")),
            params![aid, flags],
            |r| {
                let fields = (1..=indices.len()).map(|i| r.get::<_, String>(i)).collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((r.get::<_,u8>(0)?, fields))
            },
        ).optional()?;
        let Some((old_mask, mut fields)) = row else {
            return Ok(());
        };
        for ((&i, v), field) in indices.iter().zip(values).zip(&mut fields) {
            if !valid(i, field) {
                field.clone_from(v);
            }
        }
        let set = selected
            .iter()
            .map(|f| format!("{f}=?"))
            .collect::<Vec<_>>()
            .join(",");
        let mask = old_mask & !flags;
        let mut args = vec![Value::Integer(i64::from(mask))];
        args.extend(fields.into_iter().map(Value::Text));
        args.push(Value::Integer(aid));
        tx.execute(
            &format!("UPDATE video SET mask=?,{set} WHERE av=?"),
            params_from_iter(args),
        )?;
        tx.commit()?;
        self.progress.0 += u64::from(mask == 0);
        Ok(())
    }
    pub fn reset(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute_batch("DELETE FROM video; DELETE FROM settings;")?;
        tx.commit()?;
        self.progress = (0, 0);
        Ok(())
    }
    pub fn backup(&self, path: &Path) -> Result<String> {
        let count: u64 = self
            .db
            .query_row("SELECT count(*) FROM video", [], |r| r.get(0))?;
        let file = tempfile::NamedTempFile::new_in(&self.root)?;
        self.db
            .backup(rusqlite::DatabaseName::Main, file.path(), None)?;
        publish(path, |out| {
            std::io::copy(&mut fs::File::open(file.path())?, out)?;
            Ok(())
        })?;
        Ok(format!("已备份 {count} 个 AV"))
    }
    pub fn cover(&mut self, path: &Path) -> Result<String> {
        let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        validate(&source, true)?;
        let stage = tempfile::NamedTempFile::new_in(&self.root)?;
        source.backup(rusqlite::DatabaseName::Main, stage.path(), None)?;
        drop(source);
        let old = tempfile::NamedTempFile::new_in(&self.root)?;
        self.db
            .backup(rusqlite::DatabaseName::Main, old.path(), None)?;
        let result = (|| -> Result<u64> {
            self.db.restore(
                rusqlite::DatabaseName::Main,
                stage.path(),
                None::<fn(rusqlite::backup::Progress)>,
            )?;
            validate(&self.db, true)?;
            let count = self
                .db
                .query_row("SELECT count(*) FROM video", [], |r| r.get(0))?;
            self.refresh_progress()?;
            Ok(count)
        })();
        match result {
            Ok(count) => Ok(format!("已覆盖数据库，包含 {count} 个 AV")),
            Err(error) => {
                if let Err(restore) = self.db.restore(
                    rusqlite::DatabaseName::Main,
                    old.path(),
                    None::<fn(rusqlite::backup::Progress)>,
                ) {
                    let (_, saved) = old.keep()?;
                    return Err(format!(
                        "覆盖失败：{error}；旧库恢复失败：{restore}；备份：{}",
                        saved.display()
                    )
                    .into());
                }
                Err(error)
            }
        }
    }
}

fn progress(db: &Connection) -> Result<(u64, u64)> {
    Ok(db.query_row("SELECT count(*) FILTER (WHERE mask=0),count(*) FROM video WHERE validity IN ('','确认有效')",[],|r| Ok((r.get(0)?,r.get(1)?)))?)
}

fn validate(db: &Connection, full: bool) -> Result<()> {
    if db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != APP_ID
        || db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != 1
    {
        return Err("不是此版本采集器的 SQLite 数据库".into());
    }
    db.prepare(&format!(
        "SELECT av,validity,mask,{VIDEO_COLUMNS} FROM video LIMIT 0"
    ))?;
    db.prepare("SELECT id,json FROM settings LIMIT 0")?;
    if full && db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok" {
        return Err("SQLite 完整性检查未通过".into());
    }
    if full {
        let json: Option<String> = db
            .query_row("SELECT json FROM settings WHERE id=1", params![], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(json) = json {
            let (threads, wait): (u8, [u64; 5]) = serde_json::from_str(&json)?;
            crate::service_settings(threads, wait)?;
        }
    }
    Ok(())
}
