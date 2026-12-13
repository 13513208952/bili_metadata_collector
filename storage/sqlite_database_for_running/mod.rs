use super::{STAGES, VIDEO_COLUMNS, publish, valid};
use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter, types::Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const APP_ID: i64 = 0x42494c49;
const SCHEMA: &str = "PRAGMA application_id=0x42494c49; PRAGMA user_version=2;
CREATE TABLE IF NOT EXISTS video(av INTEGER PRIMARY KEY CHECK(av>0),validity TEXT NOT NULL,mask INTEGER NOT NULL CHECK(mask BETWEEN 0 AND 15),
queue_position INTEGER NOT NULL DEFAULT 0,
uid TEXT NOT NULL,title TEXT NOT NULL,published TEXT NOT NULL,tags TEXT NOT NULL,author TEXT NOT NULL,description TEXT NOT NULL,
views TEXT NOT NULL,likes TEXT NOT NULL,favorites TEXT NOT NULL,shares TEXT NOT NULL,replies TEXT NOT NULL,coins TEXT NOT NULL,comments TEXT NOT NULL,related TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS pending_video ON video(queue_position,av DESC) WHERE validity IN ('','确认有效') AND mask<>0;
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
        let mut db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        if new
            || db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                r.get::<_, u64>(0)
            })? == 0
        {
            db.execute_batch(SCHEMA)?;
        } else {
            validate(&db, false)?;
            upgrade_queue(&mut db)?;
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
        let mut stmt = self.db.prepare_cached("SELECT av,mask FROM video WHERE validity IN ('','确认有效') AND mask<>0 ORDER BY queue_position,av DESC LIMIT 11")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let av: i64 = r.get(0)?;
            if !excluded.contains(&av) {
                return Ok(Some((av, r.get::<_, u8>(1)?.trailing_zeros() as u8)));
            }
        }
        Ok(None)
    }
    pub(crate) fn defer(&mut self, aid: i64, stage: u8) -> Result<()> {
        self.db.execute(
            "UPDATE video SET queue_position = (
                SELECT COALESCE(MAX(queue_position),0)+1 FROM video WHERE validity IN ('','确认有效') AND mask<>0
            ) WHERE av=?1 AND validity IN ('','确认有效') AND mask<>0 AND (mask & ?2)!=0",
            params![aid, 1u8 << stage],
        )?;
        Ok(())
    }
    pub(crate) fn mark_unavailable(&mut self, aid: i64, code: i64) -> Result<()> {
        let removed = self.db.execute(
            "UPDATE video SET validity=? WHERE av=? AND validity IN ('','确认有效') AND mask<>0",
            params![format!("疑似{code}"), aid],
        )?;
        self.progress.1 -= removed as u64;
        Ok(())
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
        let replies = if stage == 2 && values[0] == super::COMMENTS_CLOSED {
            ",replies='0'"
        } else {
            ""
        };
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
            &format!("UPDATE video SET mask=?,{set}{replies} WHERE av=?"),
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
        upgrade_queue(&mut Connection::open(stage.path())?)?;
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

fn upgrade_queue(db: &mut Connection) -> Result<()> {
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 1 {
        let tx = db.transaction()?;
        tx.execute_batch(
            "ALTER TABLE video ADD COLUMN queue_position INTEGER NOT NULL DEFAULT 0;
             DROP INDEX IF EXISTS pending_video;
             CREATE INDEX pending_video ON video(queue_position,av DESC) WHERE validity IN ('','确认有效') AND mask<>0;
             PRAGMA user_version=2;",
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn progress(db: &Connection) -> Result<(u64, u64)> {
    Ok(db.query_row("SELECT count(*) FILTER (WHERE mask=0),count(*) FROM video WHERE validity IN ('','确认有效')",[],|r| Ok((r.get(0)?,r.get(1)?)))?)
}

fn validate(db: &Connection, full: bool) -> Result<()> {
    let version = db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
    if db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != APP_ID
        || !matches!(version, 1 | 2)
    {
        return Err("不是此版本采集器的 SQLite 数据库".into());
    }
    db.prepare(&format!(
        "SELECT av,validity,mask,{VIDEO_COLUMNS} FROM video LIMIT 0"
    ))?;
    if version == 2 {
        db.prepare("SELECT queue_position FROM video LIMIT 0")?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_and_restores_v1_without_losing_settings_or_completed_work() -> Result<()> {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp");
        let directory = tempfile::tempdir_in(tmp)?;
        {
            let mut db = Store::open(directory.path())?;
            let csv = directory.path().join("tasks.csv");
            let header = super::super::header()?.iter().collect::<Vec<_>>().join(",");
            fs::write(
                &csv,
                format!(
                    "{header}\n1,确认有效,1,t,2026/01/01/00/00/00,0,a,0,0,0,0,0,0,0,0,0\n2,确认有效,,,,,,,,,,,,,,\n"
                ),
            )?;
            db.import(&csv)?;
            db.set_options(4, [5, 10, 30, 120, 300])?;
            db.db.execute_batch(
                "DROP INDEX pending_video;
                 ALTER TABLE video DROP COLUMN queue_position;
                 CREATE INDEX pending_video ON video(av DESC) WHERE validity IN ('','确认有效') AND mask<>0;
                 PRAGMA user_version=1;",
            )?;
            db.backup(&directory.path().join("v1.sqlite"))?;
        }
        let mut db = Store::open(directory.path())?;
        assert_eq!(db.counts()?, (1, 2));
        assert_eq!(db.next(&[])?, Some((2, 0)));
        assert_eq!(db.options()?, (4, [5, 10, 30, 120, 300]));
        db.reset()?;
        db.cover(&directory.path().join("v1.sqlite"))?;
        assert_eq!(db.counts()?, (1, 2));
        assert_eq!(db.options()?, (4, [5, 10, 30, 120, 300]));
        db.defer(2, 0)?;
        assert_eq!(db.next(&[])?, Some((2, 0)));
        Ok(())
    }

    #[test]
    fn closed_comments_and_unavailable_videos_remain_distinct_in_export() -> Result<()> {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp");
        let dir = tempfile::tempdir_in(tmp)?;
        let source = dir.path().join("tasks.csv");
        let header = super::super::header()?;
        let mut writer = csv::Writer::from_path(&source)?;
        writer.write_record(&header)?;
        writer.write_record([
            "1",
            "确认有效",
            "1",
            "t",
            "2026/01/01/00/00/00",
            "0",
            "a",
            "0",
            "0",
            "0",
            "0",
            "0",
            "42",
            "0",
            "",
            "0",
        ])?;
        let mut incomplete = [""; 16];
        incomplete[0] = "2";
        incomplete[1] = "确认有效";
        writer.write_record(incomplete)?;
        incomplete[0] = "3";
        writer.write_record(incomplete)?;
        writer.flush()?;
        let mut store = Store::open(dir.path())?;
        store.import(&source)?;
        store.complete(1, 2, &[super::super::COMMENTS_CLOSED.to_owned()])?;
        store.mark_unavailable(2, 62012)?;
        store.import(&source)?;
        assert_eq!(store.counts()?, (1, 2));
        assert_eq!(store.next(&[])?, Some((3, 0)));
        assert_eq!(store.next(&[3])?, None);
        let output = dir.path().join("results.csv");
        store.output(&output)?;
        let rows: Vec<_> = csv::Reader::from_path(output)?
            .into_records()
            .collect::<csv::Result<_>>()?;
        assert_eq!(rows.len(), 2);
        assert_eq!((&rows[0][0], &rows[0][1]), ("2", "疑似62012"));
        assert_eq!(
            (&rows[1][0], &rows[1][12], &rows[1][14]),
            ("1", "0", super::super::COMMENTS_CLOSED)
        );
        Ok(())
    }
}
