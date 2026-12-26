use super::{
    apply_auto_limit, detect_query_type, extract_single_table, is_select_like,
    split_sql_statements, DbDriver, MAX_DISPLAY_ROWS,
};
use crate::models::{
    BatchExecutionResult, BatchStatementResult, CellValue, ColumnDef, ConnectionProfile, DbKind,
    IndexDef, QueryResult, RowChangeSet, TableInfo, TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use rusqlite::{types::ValueRef, Connection};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use uuid::Uuid;

pub struct SqliteDriver {
    conn: Mutex<Connection>,
    db_path: String,
    active_tx: Mutex<Option<String>>,
}

impl SqliteDriver {
    pub fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let path = profile
            .file_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| anyhow!("SQLite file path is required"))?;
        if path != ":memory:" && !Path::new(path).exists() {
            return Err(anyhow!("SQLite database file not found: {}", path));
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        Ok(Self {
            conn: Mutex::new(conn),
            db_path: path.to_string(),
            active_tx: Mutex::new(None),
        })
    }

    pub fn create_new_db(path: &str) -> Result<String> {
        let p = Path::new(path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode = WAL;")?;
        Ok(path.to_string())
    }

    pub fn create_sample_db(path: &str) -> Result<String> {
        let p = Path::new(path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        if p.exists() {
            std::fs::remove_file(p)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            CREATE TABLE users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                email TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'user',
                profile_json TEXT,
                is_active INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );
            CREATE INDEX idx_users_role ON users(role);

            CREATE TABLE products (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                sku TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                price INTEGER NOT NULL,
                stock INTEGER NOT NULL DEFAULT 0,
                metadata TEXT
            );

            CREATE TABLE orders (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL,
                product_id INTEGER NOT NULL,
                quantity INTEGER NOT NULL,
                total_amount INTEGER NOT NULL,
                status TEXT NOT NULL,
                ordered_at TEXT NOT NULL,
                FOREIGN KEY (user_id) REFERENCES users(id),
                FOREIGN KEY (product_id) REFERENCES products(id)
            );
            CREATE INDEX idx_orders_user_id ON orders(user_id);
            CREATE INDEX idx_orders_status ON orders(status);

            CREATE TABLE attachments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                owner_id INTEGER NOT NULL,
                filename TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                payload BLOB NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE legacy_temp_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                message TEXT
            );
            "#,
        )?;

        let tx = conn.unchecked_transaction()?;
        for i in 1..=50 {
            let role = if i <= 3 {
                "admin"
            } else if i <= 12 {
                "manager"
            } else {
                "user"
            };
            let profile_json = serde_json::json!({
                "tier": if i % 5 == 0 { "enterprise" } else { "standard" },
                "preferences": { "theme": if i % 2 == 0 { "dark" } else { "light" }, "alerts": true },
                "tags": ["active", role]
            })
            .to_string();
            tx.execute(
                "INSERT INTO users (email, name, role, profile_json, is_active, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    format!("user{:03}@example.com", i),
                    format!("User {:03}", i),
                    role,
                    profile_json,
                    if i % 11 == 0 { 0 } else { 1 },
                    format!("2026-{:02}-{:02} 10:00:00", (i % 12) + 1, (i % 28) + 1)
                ],
            )?;
        }
        for i in 1..=20 {
            let meta = serde_json::json!({
                "category": if i % 2 == 0 { "hardware" } else { "software" },
                "specs": { "weight_g": i * 120, "warranty_months": 12 }
            })
            .to_string();
            tx.execute(
                "INSERT INTO products (sku, title, price, stock, metadata) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    format!("SKU-{:04}", i),
                    format!("Product Item {}", i),
                    i * 1500,
                    (i * 7) % 100,
                    meta
                ],
            )?;
        }
        let statuses = ["pending", "paid", "shipped", "delivered", "cancelled"];
        // Insert 1250 rows so the >1000 row cap warning & Export can be tested directly!
        for i in 1..=1250 {
            let uid = (i % 50) + 1;
            let pid = (i % 20) + 1;
            let qty = (i % 5) + 1;
            let total = qty * pid * 1500;
            tx.execute(
                "INSERT INTO orders (user_id, product_id, quantity, total_amount, status, ordered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    uid,
                    pid,
                    qty,
                    total,
                    statuses[(i as usize) % statuses.len()],
                    format!("2026-{:02}-{:02} {:02}:{:02}:00", (i % 12) + 1, (i % 28) + 1, i % 24, i % 60)
                ],
            )?;
        }
        // Sample binary BLOB attachments
        let png_stub: Vec<u8> = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52,
        ];
        tx.execute(
            "INSERT INTO attachments (owner_id, filename, mime_type, payload, created_at) VALUES (1, 'sample_header.png', 'image/png', ?1, '2026-12-01 09:00:00')",
            rusqlite::params![png_stub],
        )?;
        tx.execute(
            "INSERT INTO attachments (owner_id, filename, mime_type, payload, created_at) VALUES (2, 'report_sample.bin', 'application/octet-stream', ?1, '2026-12-02 14:30:00')",
            rusqlite::params![b"DBToolRW binary download test payload 0123456789".to_vec()],
        )?;
        tx.commit()?;
        Ok(path.to_string())
    }

    fn value_ref_to_cell(vr: ValueRef<'_>) -> CellValue {
        match vr {
            ValueRef::Null => CellValue::Null,
            ValueRef::Integer(i) => CellValue::i64(i),
            ValueRef::Real(f) => CellValue::f64(f),
            ValueRef::Text(bytes) => {
                let s = String::from_utf8_lossy(bytes).to_string();
                let trimmed = s.trim();
                if (trimmed.starts_with('{') && trimmed.ends_with('}'))
                    || (trimmed.starts_with('[') && trimmed.ends_with(']'))
                {
                    if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                        if json_val.is_object() || json_val.is_array() {
                            return CellValue::nested(json_val);
                        }
                    }
                }
                CellValue::String(s)
            }
            ValueRef::Blob(bytes) => CellValue::binary(bytes),
        }
    }

    fn json_to_rusqlite_param(v: &serde_json::Value) -> rusqlite::types::Value {
        match v {
            serde_json::Value::Null => rusqlite::types::Value::Null,
            serde_json::Value::Bool(b) => rusqlite::types::Value::Integer(if *b { 1 } else { 0 }),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    rusqlite::types::Value::Integer(i)
                } else if let Some(f) = n.as_f64() {
                    rusqlite::types::Value::Real(f)
                } else {
                    rusqlite::types::Value::Text(n.to_string())
                }
            }
            serde_json::Value::String(s) => rusqlite::types::Value::Text(s.clone()),
            other => rusqlite::types::Value::Text(other.to_string()),
        }
    }

    fn read_table_columns(conn: &Connection, table: &str) -> Result<Vec<ColumnDef>> {
        let sql = format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""));
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(1)?;
            let data_type: String = row.get::<_, String>(2).unwrap_or_default();
            let notnull: i64 = row.get(3)?;
            let dflt: Option<String> = row.get(4)?;
            let pk: i64 = row.get(5)?;
            let is_binary = data_type.to_uppercase().contains("BLOB")
                || data_type.to_uppercase().contains("BINARY");
            Ok(ColumnDef {
                name,
                data_type,
                nullable: notnull == 0,
                is_primary_key: pk > 0,
                default_value: dflt,
                comment: None,
                is_binary: Some(is_binary),
                extra: if pk > 0 { Some("PK".to_string()) } else { None },
            })
        })?;
        let mut cols = Vec::new();
        for r in rows {
            cols.push(r?);
        }
        Ok(cols)
    }
}

#[async_trait]
impl DbDriver for SqliteDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let v: String = conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
        Ok(Some(format!("SQLite {} ({})", v, self.db_path)))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let mut stmt = conn.prepare("PRAGMA database_list")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        if list.is_empty() {
            list.push("main".to_string());
        }
        Ok(list)
    }

    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let mut stmt = conn.prepare(
            "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (name, ttype) = r?;
            let count: Option<i64> = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM \"{}\"", name.replace('"', "\"\"")),
                    [],
                    |row| row.get(0),
                )
                .ok();
            out.push(TableInfo {
                name,
                schema: "main".to_string(),
                comment: None,
                row_count_estimate: count,
                table_type: Some(ttype.to_uppercase()),
            });
        }
        Ok(out)
    }

    async fn get_table_layout(&self, _schema: &str, table: &str) -> Result<TableLayout> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let columns = Self::read_table_columns(&conn, table)?;

        let mut indexes = Vec::new();
        let idx_sql = format!("PRAGMA index_list(\"{}\")", table.replace('"', "\"\""));
        if let Ok(mut stmt) = conn.prepare(&idx_sql) {
            let list: Vec<(String, bool, String)> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)? != 0,
                        r.get::<_, String>(3).unwrap_or_default(),
                    ))
                })?
                .filter_map(|x| x.ok())
                .collect();
            for (iname, unique, origin) in list {
                let info_sql = format!("PRAGMA index_info(\"{}\")", iname.replace('"', "\"\""));
                let cols: Vec<String> = conn
                    .prepare(&info_sql)
                    .and_then(|mut s| {
                        s.query_map([], |r| r.get::<_, String>(2))
                            .map(|rows| rows.filter_map(|c| c.ok()).collect())
                    })
                    .unwrap_or_default();
                let def: Option<String> = conn
                    .query_row(
                        "SELECT sql FROM sqlite_master WHERE type='index' AND name=?1",
                        [&iname],
                        |r| r.get(0),
                    )
                    .ok()
                    .flatten();
                indexes.push(IndexDef {
                    name: iname,
                    columns: cols,
                    unique,
                    index_type: Some(if origin == "pk" {
                        "PRIMARY".to_string()
                    } else {
                        "BTREE".to_string()
                    }),
                    definition: def,
                });
            }
        }

        let create_sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name=?1 AND type IN ('table','view')",
                [table],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| format!("-- No DDL found for {}", table));

        Ok(TableLayout {
            schema: "main".to_string(),
            table_name: table.to_string(),
            columns,
            indexes,
            create_sql,
        })
    }

    async fn execute_query(
        &self,
        sql: &str,
        _schema: &str,
        auto_limit: Option<usize>,
        for_export: bool,
    ) -> Result<QueryResult> {
        let start = Instant::now();
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let qtype = detect_query_type(sql);

        if qtype == "select" {
            let final_sql = if for_export {
                sql.trim().trim_end_matches(';').to_string()
            } else if let Some(lim) = auto_limit {
                apply_auto_limit(sql, &DbKind::Sqlite, lim)
            } else {
                sql.trim().trim_end_matches(';').to_string()
            };

            let single_table = extract_single_table(&final_sql);
            let table_col_map: HashMap<String, ColumnDef> = single_table
                .as_ref()
                .and_then(|(_, t)| Self::read_table_columns(&conn, t).ok())
                .map(|cols| cols.into_iter().map(|c| (c.name.clone(), c)).collect())
                .unwrap_or_default();

            let mut stmt = conn.prepare(&final_sql)?;
            let col_count = stmt.column_count();
            let col_names: Vec<String> = (0..col_count)
                .map(|i| stmt.column_name(i).unwrap_or("col").to_string())
                .collect();

            let mut rows_out: Vec<Vec<CellValue>> = Vec::new();
            let mut total_fetched = 0usize;
            let mut truncated = false;
            let mut raw_rows = stmt.query([])?;
            while let Some(row) = raw_rows.next()? {
                total_fetched += 1;
                if !for_export && rows_out.len() >= MAX_DISPLAY_ROWS {
                    truncated = true;
                    break;
                }
                let mut rvals = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    rvals.push(Self::value_ref_to_cell(row.get_ref(i)?));
                }
                rows_out.push(rvals);
            }

            let columns: Vec<ColumnDef> = col_names
                .into_iter()
                .enumerate()
                .map(|(idx, name)| {
                    if let Some(meta) = table_col_map.get(&name) {
                        meta.clone()
                    } else {
                        let is_bin = rows_out
                            .iter()
                            .any(|r| matches!(r.get(idx), Some(CellValue::Binary { .. })));
                        ColumnDef {
                            name,
                            data_type: if is_bin { "BLOB" } else { "TEXT" }.to_string(),
                            nullable: true,
                            is_primary_key: false,
                            default_value: None,
                            comment: None,
                            is_binary: Some(is_bin),
                            extra: None,
                        }
                    }
                })
                .collect();

            return Ok(QueryResult {
                query_type: "select".to_string(),
                columns,
                rows: rows_out,
                total_fetched,
                has_more: truncated,
                truncated_at_1000: truncated,
                affected_rows: 0,
                execution_ms: start.elapsed().as_millis(),
                transaction_id: None,
                message: None,
                source_table: single_table.as_ref().map(|(_, t)| t.clone()),
                source_schema: single_table.and_then(|(s, _)| s).or(Some("main".to_string())),
            });
        }

        // Non-SELECT: begin transaction and await user Commit/Rollback confirmation
        {
            let tx_guard = self.active_tx.lock().map_err(|e| anyhow!("{}", e))?;
            if tx_guard.is_some() {
                return Err(anyhow!(
                    "Another transaction is already pending. Please Commit or Rollback first."
                ));
            }
        }
        conn.execute_batch("BEGIN TRANSACTION;")?;
        let tx_id = Uuid::new_v4().to_string();
        match conn.execute(sql, []) {
            Ok(affected) => {
                *self.active_tx.lock().map_err(|e| anyhow!("{}", e))? = Some(tx_id.clone());
                Ok(QueryResult {
                    query_type: qtype.to_string(),
                    columns: vec![],
                    rows: vec![],
                    total_fetched: 0,
                    has_more: false,
                    truncated_at_1000: false,
                    affected_rows: affected as i64,
                    execution_ms: start.elapsed().as_millis(),
                    transaction_id: Some(tx_id),
                    message: Some(format!("{} row(s) affected (pending commit/rollback)", affected)),
                    source_table: None,
                    source_schema: None,
                })
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(anyhow!("{}", e))
            }
        }
    }

    async fn execute_batch(&self, sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        let stmts = split_sql_statements(sql);
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        {
            let tx_guard = self.active_tx.lock().map_err(|e| anyhow!("{}", e))?;
            if tx_guard.is_some() {
                return Err(anyhow!(
                    "Another transaction is already pending. Please Commit or Rollback first."
                ));
            }
        }

        conn.execute_batch("BEGIN TRANSACTION;")?;
        let tx_id = Uuid::new_v4().to_string();
        let mut results = Vec::new();
        let mut total_affected = 0i64;
        let mut has_errors = false;

        for (i, stmt_sql) in stmts.iter().enumerate() {
            let t0 = Instant::now();
            if is_select_like(stmt_sql) {
                results.push(BatchStatementResult {
                    index: i + 1,
                    sql: stmt_sql.clone(),
                    status: "skipped_select".to_string(),
                    affected_rows: 0,
                    message: "SELECT statement ignored".to_string(),
                    execution_ms: t0.elapsed().as_millis(),
                });
                continue;
            }
            match conn.execute(stmt_sql, []) {
                Ok(n) => {
                    total_affected += n as i64;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: stmt_sql.clone(),
                        status: "executed".to_string(),
                        affected_rows: n as i64,
                        message: format!("{} row(s) affected", n),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
                Err(e) => {
                    has_errors = true;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: stmt_sql.clone(),
                        status: "error".to_string(),
                        affected_rows: 0,
                        message: e.to_string(),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
            }
        }

        *self.active_tx.lock().map_err(|e| anyhow!("{}", e))? = Some(tx_id.clone());
        Ok(BatchExecutionResult {
            transaction_id: Some(tx_id),
            results,
            total_affected,
            has_errors,
        })
    }

    async fn commit_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().map_err(|e| anyhow!("{}", e))?;
        if guard.as_deref() != Some(tx_id) {
            return Err(anyhow!("Transaction ID mismatch or already closed"));
        }
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        conn.execute_batch("COMMIT;")?;
        *guard = None;
        Ok(())
    }

    async fn rollback_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().map_err(|e| anyhow!("{}", e))?;
        if guard.as_deref() != Some(tx_id) {
            return Err(anyhow!("Transaction ID mismatch or already closed"));
        }
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let _ = conn.execute_batch("ROLLBACK;");
        *guard = None;
        Ok(())
    }

    async fn apply_row_changes(&self, changes: RowChangeSet) -> Result<i64> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let tbl = format!("\"{}\"", changes.table_name.replace('"', "\"\""));
        let mut affected = 0i64;
        conn.execute_batch("BEGIN TRANSACTION;")?;
        let res: Result<()> = (|| {
            // Deletes
            for del in &changes.deletes {
                if changes.primary_keys.is_empty() {
                    return Err(anyhow!("Primary key required for DELETE"));
                }
                let where_clause = changes
                    .primary_keys
                    .iter()
                    .enumerate()
                    .map(|(i, pk)| format!("\"{}\" = ?{}", pk.replace('"', "\"\""), i + 1))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let params: Vec<rusqlite::types::Value> = changes
                    .primary_keys
                    .iter()
                    .map(|pk| {
                        del.pk
                            .get(pk)
                            .map(Self::json_to_rusqlite_param)
                            .unwrap_or(rusqlite::types::Value::Null)
                    })
                    .collect();
                let sql = format!("DELETE FROM {} WHERE {}", tbl, where_clause);
                affected += conn.execute(&sql, rusqlite::params_from_iter(params))? as i64;
            }
            // Updates
            for upd in &changes.updates {
                if changes.primary_keys.is_empty() {
                    return Err(anyhow!("Primary key required for UPDATE"));
                }
                if upd.changes.is_empty() {
                    continue;
                }
                let mut params: Vec<rusqlite::types::Value> = Vec::new();
                let mut set_parts = Vec::new();
                for (col, val) in &upd.changes {
                    params.push(Self::json_to_rusqlite_param(val));
                    set_parts.push(format!("\"{}\" = ?{}", col.replace('"', "\"\""), params.len()));
                }
                let mut where_parts = Vec::new();
                for pk in &changes.primary_keys {
                    params.push(
                        upd.pk
                            .get(pk)
                            .map(Self::json_to_rusqlite_param)
                            .unwrap_or(rusqlite::types::Value::Null),
                    );
                    where_parts.push(format!("\"{}\" = ?{}", pk.replace('"', "\"\""), params.len()));
                }
                let sql = format!(
                    "UPDATE {} SET {} WHERE {}",
                    tbl,
                    set_parts.join(", "),
                    where_parts.join(" AND ")
                );
                affected += conn.execute(&sql, rusqlite::params_from_iter(params))? as i64;
            }
            // Inserts
            for ins in &changes.inserts {
                let mut cols = Vec::new();
                let mut placeholders = Vec::new();
                let mut params: Vec<rusqlite::types::Value> = Vec::new();
                for (col, val) in ins {
                    cols.push(format!("\"{}\"", col.replace('"', "\"\"")));
                    params.push(Self::json_to_rusqlite_param(val));
                    placeholders.push(format!("?{}", params.len()));
                }
                if cols.is_empty() {
                    continue;
                }
                let sql = format!(
                    "INSERT INTO {} ({}) VALUES ({})",
                    tbl,
                    cols.join(", "),
                    placeholders.join(", ")
                );
                affected += conn.execute(&sql, rusqlite::params_from_iter(params))? as i64;
            }
            Ok(())
        })();

        match res {
            Ok(_) => {
                conn.execute_batch("COMMIT;")?;
                Ok(affected)
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        let conn = self.conn.lock().map_err(|e| anyhow!("{}", e))?;
        let exp = format!("EXPLAIN QUERY PLAN {}", sql.trim().trim_end_matches(';'));
        let mut stmt = conn.prepare(&exp)?;
        let lines: Vec<String> = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                let parent: i64 = r.get(1)?;
                let detail: String = r.get(3)?;
                Ok(format!("[id={} parent={}] {}", id, parent, detail))
            })?
            .filter_map(|x| x.ok())
            .collect();
        Ok(lines.join("\n"))
    }
}
