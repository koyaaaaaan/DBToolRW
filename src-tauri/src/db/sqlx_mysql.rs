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
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions, MySqlRow};
use sqlx::{Column, Row, Transaction, TypeInfo, ValueRef};
use std::collections::HashMap;
use std::time::Instant;
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct MysqlDriver {
    pool: MySqlPool,
    db_kind: DbKind,
    default_schema: String,
    active_tx: Mutex<Option<(String, Transaction<'static, sqlx::MySql>)>>,
}

impl MysqlDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 3306 } else { profile.port };
        let mut opts = MySqlConnectOptions::new()
            .host(&profile.host)
            .port(port)
            .username(&profile.username)
            .password(profile.password.as_deref().unwrap_or(""));
        if !profile.schema.is_empty() {
            opts = opts.database(&profile.schema);
        }
        let pool = MySqlPoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await?;
        Ok(Self {
            pool,
            db_kind: profile.db_kind.clone(),
            default_schema: profile.schema.clone(),
            active_tx: Mutex::new(None),
        })
    }

    fn row_value_to_cell(row: &MySqlRow, idx: usize) -> CellValue {
        let vref = match row.try_get_raw(idx) {
            Ok(v) => v,
            Err(_) => return CellValue::Null,
        };
        if vref.is_null() {
            return CellValue::Null;
        }
        let tname = vref.type_info().name().to_uppercase();
        if tname.contains("BLOB") || tname.contains("BINARY") || tname.contains("VARBINARY") {
            if let Ok(b) = row.try_get::<Vec<u8>, _>(idx) {
                return CellValue::binary(&b);
            }
        }
        if tname == "JSON" {
            if let Ok(j) = row.try_get::<serde_json::Value, _>(idx) {
                return CellValue::nested(j);
            }
        }
        if let Ok(v) = row.try_get::<i64, _>(idx) {
            return CellValue::i64(v);
        }
        if let Ok(v) = row.try_get::<u64, _>(idx) {
            return CellValue::String(v.to_string());
        }
        if let Ok(v) = row.try_get::<f64, _>(idx) {
            return CellValue::f64(v);
        }
        if let Ok(v) = row.try_get::<bool, _>(idx) {
            return CellValue::Bool(v);
        }
        if let Ok(v) = row.try_get::<String, _>(idx) {
            return CellValue::String(v);
        }
        if let Ok(v) = row.try_get::<chrono::NaiveDateTime, _>(idx) {
            return CellValue::String(v.format("%Y-%m-%d %H:%M:%S").to_string());
        }
        if let Ok(v) = row.try_get::<chrono::NaiveDate, _>(idx) {
            return CellValue::String(v.format("%Y-%m-%d").to_string());
        }
        if let Ok(v) = row.try_get::<Vec<u8>, _>(idx) {
            if let Ok(s) = String::from_utf8(v.clone()) {
                return CellValue::String(s);
            }
            return CellValue::binary(&v);
        }
        CellValue::Null
    }
}

#[async_trait]
impl DbDriver for MysqlDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let row = sqlx::query("SELECT VERSION()").fetch_one(&self.pool).await?;
        let v: String = row.try_get(0).unwrap_or_default();
        Ok(Some(v))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        let rows = sqlx::query("SHOW DATABASES").fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| r.try_get::<String, _>(0).ok())
            .collect())
    }

    async fn list_tables(&self, schema: &str) -> Result<Vec<TableInfo>> {
        let target = if schema.is_empty() {
            &self.default_schema
        } else {
            schema
        };
        let rows = sqlx::query(
            "SELECT TABLE_NAME, TABLE_COMMENT, TABLE_ROWS, TABLE_TYPE FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
        )
        .bind(target)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| TableInfo {
                name: r.try_get(0).unwrap_or_default(),
                schema: target.to_string(),
                comment: r.try_get::<String, _>(1).ok().filter(|s| !s.is_empty()),
                row_count_estimate: r.try_get::<u64, _>(2).ok().map(|x| x as i64),
                table_type: r.try_get(3).ok(),
            })
            .collect())
    }

    async fn get_table_layout(&self, schema: &str, table: &str) -> Result<TableLayout> {
        let target = if schema.is_empty() {
            &self.default_schema
        } else {
            schema
        };
        let col_rows = sqlx::query(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT, COLUMN_COMMENT, EXTRA
             FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
        )
        .bind(target)
        .bind(table)
        .fetch_all(&self.pool)
        .await?;

        let columns: Vec<ColumnDef> = col_rows
            .into_iter()
            .map(|r| {
                let dtype: String = r.try_get(1).unwrap_or_default();
                let is_bin = dtype.to_uppercase().contains("BLOB")
                    || dtype.to_uppercase().contains("BINARY");
                ColumnDef {
                    name: r.try_get(0).unwrap_or_default(),
                    data_type: dtype,
                    nullable: r.try_get::<String, _>(2).unwrap_or_default() == "YES",
                    is_primary_key: r.try_get::<String, _>(3).unwrap_or_default() == "PRI",
                    default_value: r.try_get(4).ok(),
                    comment: r.try_get::<String, _>(5).ok().filter(|s| !s.is_empty()),
                    is_binary: Some(is_bin),
                    extra: r.try_get::<String, _>(6).ok().filter(|s| !s.is_empty()),
                }
            })
            .collect();

        let idx_rows = sqlx::query(
            "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME, INDEX_TYPE FROM INFORMATION_SCHEMA.STATISTICS
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY INDEX_NAME, SEQ_IN_INDEX",
        )
        .bind(target)
        .bind(table)
        .fetch_all(&self.pool)
        .await?;

        let mut idx_map: HashMap<String, IndexDef> = HashMap::new();
        for r in idx_rows {
            let name: String = r.try_get(0).unwrap_or_default();
            let non_unique: i64 = r.try_get(1).unwrap_or(1);
            let col: String = r.try_get(2).unwrap_or_default();
            let itype: String = r.try_get(3).unwrap_or_default();
            let entry = idx_map.entry(name.clone()).or_insert(IndexDef {
                name,
                columns: vec![],
                unique: non_unique == 0,
                index_type: Some(itype),
                definition: None,
            });
            entry.columns.push(col);
        }

        let create_sql = sqlx::query(&format!(
            "SHOW CREATE TABLE `{}`.`{}`",
            target.replace('`', "``"),
            table.replace('`', "``")
        ))
        .fetch_one(&self.pool)
        .await
        .ok()
        .and_then(|r| r.try_get::<String, _>(1).ok())
        .unwrap_or_default();

        Ok(TableLayout {
            schema: target.to_string(),
            table_name: table.to_string(),
            columns,
            indexes: idx_map.into_values().collect(),
            create_sql,
        })
    }

    async fn execute_query(
        &self,
        sql: &str,
        schema: &str,
        auto_limit: Option<usize>,
        for_export: bool,
    ) -> Result<QueryResult> {
        let start = Instant::now();
        let qtype = detect_query_type(sql);
        if qtype == "select" {
            let final_sql = if for_export {
                sql.trim().trim_end_matches(';').to_string()
            } else if let Some(lim) = auto_limit {
                apply_auto_limit(sql, &self.db_kind, lim)
            } else {
                sql.trim().trim_end_matches(';').to_string()
            };
            let single = extract_single_table(&final_sql);
            let rows = sqlx::query(&final_sql).fetch_all(&self.pool).await?;
            let total_fetched = rows.len();
            let truncated = !for_export && total_fetched > MAX_DISPLAY_ROWS;

            let col_meta: HashMap<String, ColumnDef> = if let Some((s, t)) = &single {
                let target_s = s.as_deref().unwrap_or(schema);
                self.get_table_layout(target_s, t)
                    .await
                    .map(|l| l.columns.into_iter().map(|c| (c.name.clone(), c)).collect())
                    .unwrap_or_default()
            } else {
                HashMap::new()
            };

            let columns: Vec<ColumnDef> = rows
                .first()
                .map(|r| {
                    r.columns()
                        .iter()
                        .map(|c| {
                            let name = c.name().to_string();
                            col_meta.get(&name).cloned().unwrap_or(ColumnDef {
                                name,
                                data_type: c.type_info().name().to_string(),
                                nullable: true,
                                is_primary_key: false,
                                default_value: None,
                                comment: None,
                                is_binary: Some(
                                    c.type_info().name().to_uppercase().contains("BLOB")
                                        || c.type_info().name().to_uppercase().contains("BINARY"),
                                ),
                                extra: None,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            let take = if for_export {
                rows.len()
            } else {
                rows.len().min(MAX_DISPLAY_ROWS)
            };
            let out_rows: Vec<Vec<CellValue>> = rows
                .iter()
                .take(take)
                .map(|r| (0..r.len()).map(|i| Self::row_value_to_cell(r, i)).collect())
                .collect();

            return Ok(QueryResult {
                query_type: "select".to_string(),
                columns,
                rows: out_rows,
                total_fetched,
                has_more: truncated,
                truncated_at_1000: truncated,
                affected_rows: 0,
                execution_ms: start.elapsed().as_millis(),
                transaction_id: None,
                message: None,
                source_table: single.as_ref().map(|(_, t)| t.clone()),
                source_schema: single.and_then(|(s, _)| s).or_else(|| Some(schema.to_string())),
            });
        }

        let mut tx_guard = self.active_tx.lock().await;
        if tx_guard.is_some() {
            return Err(anyhow!("Another transaction is already pending."));
        }
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(sql).execute(&mut *tx).await;
        match res {
            Ok(done) => {
                let id = Uuid::new_v4().to_string();
                let affected = done.rows_affected() as i64;
                *tx_guard = Some((id.clone(), tx));
                Ok(QueryResult {
                    query_type: qtype.to_string(),
                    columns: vec![],
                    rows: vec![],
                    total_fetched: 0,
                    has_more: false,
                    truncated_at_1000: false,
                    affected_rows: affected,
                    execution_ms: start.elapsed().as_millis(),
                    transaction_id: Some(id),
                    message: Some(format!("{} row(s) affected", affected)),
                    source_table: None,
                    source_schema: None,
                })
            }
            Err(e) => {
                let _ = tx.rollback().await;
                Err(anyhow!("{}", e))
            }
        }
    }

    async fn execute_batch(&self, sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        let mut tx_guard = self.active_tx.lock().await;
        if tx_guard.is_some() {
            return Err(anyhow!("Another transaction is already pending."));
        }
        let stmts = split_sql_statements(sql);
        let mut tx = self.pool.begin().await?;
        let mut results = Vec::new();
        let mut total_affected = 0i64;
        let mut has_errors = false;

        for (i, s) in stmts.iter().enumerate() {
            let t0 = Instant::now();
            if is_select_like(s) {
                results.push(BatchStatementResult {
                    index: i + 1,
                    sql: s.clone(),
                    status: "skipped_select".to_string(),
                    affected_rows: 0,
                    message: "SELECT ignored".to_string(),
                    execution_ms: t0.elapsed().as_millis(),
                });
                continue;
            }
            match sqlx::query(s).execute(&mut *tx).await {
                Ok(done) => {
                    let n = done.rows_affected() as i64;
                    total_affected += n;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: s.clone(),
                        status: "executed".to_string(),
                        affected_rows: n,
                        message: format!("{} row(s) affected", n),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
                Err(e) => {
                    has_errors = true;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: s.clone(),
                        status: "error".to_string(),
                        affected_rows: 0,
                        message: e.to_string(),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
            }
        }
        let id = Uuid::new_v4().to_string();
        *tx_guard = Some((id.clone(), tx));
        Ok(BatchExecutionResult {
            transaction_id: Some(id),
            results,
            total_affected,
            has_errors,
        })
    }

    async fn commit_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().await;
        if let Some((id, tx)) = guard.take() {
            if id == tx_id {
                tx.commit().await?;
                return Ok(());
            }
            *guard = Some((id, tx));
        }
        Err(anyhow!("Transaction not found"))
    }

    async fn rollback_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().await;
        if let Some((id, tx)) = guard.take() {
            if id == tx_id {
                tx.rollback().await?;
                return Ok(());
            }
            *guard = Some((id, tx));
        }
        Err(anyhow!("Transaction not found"))
    }

    async fn apply_row_changes(&self, changes: RowChangeSet) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        let tbl = if changes.schema.is_empty() {
            format!("`{}`", changes.table_name.replace('`', "``"))
        } else {
            format!(
                "`{}`.`{}`",
                changes.schema.replace('`', "``"),
                changes.table_name.replace('`', "``")
            )
        };
        let mut affected = 0i64;
        for del in &changes.deletes {
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "`{}` = {}",
                        pk.replace('`', "``"),
                        del.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            let r = sqlx::query(&format!("DELETE FROM {} WHERE {}", tbl, wh))
                .execute(&mut *tx)
                .await?;
            affected += r.rows_affected() as i64;
        }
        for upd in &changes.updates {
            if upd.changes.is_empty() {
                continue;
            }
            let sets = upd
                .changes
                .iter()
                .map(|(k, v)| format!("`{}` = {}", k.replace('`', "``"), super::json_to_sql_literal(v)))
                .collect::<Vec<_>>()
                .join(", ");
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "`{}` = {}",
                        pk.replace('`', "``"),
                        upd.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            let r = sqlx::query(&format!("UPDATE {} SET {} WHERE {}", tbl, sets, wh))
                .execute(&mut *tx)
                .await?;
            affected += r.rows_affected() as i64;
        }
        for ins in &changes.inserts {
            if ins.is_empty() {
                continue;
            }
            let cols = ins.keys().map(|k| format!("`{}`", k.replace('`', "``"))).collect::<Vec<_>>();
            let vals = ins.values().map(super::json_to_sql_literal).collect::<Vec<_>>();
            let r = sqlx::query(&format!(
                "INSERT INTO {} ({}) VALUES ({})",
                tbl,
                cols.join(", "),
                vals.join(", ")
            ))
            .execute(&mut *tx)
            .await?;
            affected += r.rows_affected() as i64;
        }
        tx.commit().await?;
        Ok(affected)
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        let rows = sqlx::query(&format!("EXPLAIN {}", sql.trim().trim_end_matches(';')))
            .fetch_all(&self.pool)
            .await?;
        let mut lines = Vec::new();
        for r in rows {
            let parts: Vec<String> = (0..r.len())
                .map(|i| match Self::row_value_to_cell(&r, i) {
                    CellValue::Null => "NULL".to_string(),
                    CellValue::String(s) => s,
                    CellValue::Number(n) => n.to_string(),
                    CellValue::Bool(b) => b.to_string(),
                    _ => "...".to_string(),
                })
                .collect();
            lines.push(parts.join(" | "));
        }
        Ok(lines.join("\n"))
    }
}
