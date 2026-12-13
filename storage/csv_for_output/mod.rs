use super::{FIELDS, Store, VIDEO_COLUMNS, header, publish};
use crate::Result;
use std::{io::Write, path::Path};

impl Store {
    pub fn output(&self, path: &Path) -> Result<String> {
        let mut path = path.to_owned();
        if path.extension().is_none() {
            path.set_extension("csv");
        }
        let count = publish(&path, |file| {
            file.write_all(b"\xef\xbb\xbf")?;
            let mut out = csv::Writer::from_writer(file);
            out.write_record(&header()?)?;
            let mut q = self.db.prepare(&format!("SELECT av,validity,{VIDEO_COLUMNS} FROM video WHERE (validity IN ('','确认有效') AND mask=0) OR validity IN ('疑似-404','疑似62002','疑似62004','疑似62012') ORDER BY av DESC"))?;
            let mut rows = q.query([])?;
            let mut count = 0u64;
            while let Some(row) = rows.next()? {
                let mut record = csv::StringRecord::new();
                record.push_field(&row.get::<_, i64>(0)?.to_string());
                for i in 1..FIELDS + 2 {
                    record.push_field(row.get_ref(i)?.as_str()?);
                }
                out.write_record(&record)?;
                count += 1;
            }
            out.flush()?;
            Ok(count)
        })?;
        Ok(format!(
            "导出 {count} 个完整或待复核 AV：{}",
            path.display()
        ))
    }
}
