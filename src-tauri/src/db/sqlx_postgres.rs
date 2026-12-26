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
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgRow};
use sqlx::{Column, Row, Transaction, TypeInfo, ValueRef};
use std::collections::HashMap;
use std::time::Instant;
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct PostgresDriver {
    pool: PgPool,
    default_schema: String,
    active_tx: Mutex<Option<(String, Transaction<'static, sqlx::Postgres>)>>,
}

impl PostgresDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 5432 } else { profile.port };
        let db_name = profile
            .extra
            .as_ref()
            .and_then(|e| e.get("database"))
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("postgres");
        let opts = PgConnectOptions::new()
            .host(&profile.host)
            .port(port)
            .username(&profile.username)
            .password(profile.password.as_deref().unwrap_or(""))
            .database(db_name);
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await?;
        Ok(Self {
            pool,
            default_schema: if profile.schema.is_empty() {
                "public".to_string()
            } else {
                profile.schema.clone()
            },
            active_tx: Mutex::new(None),
        })
    }

    fn row_value_to_cell(row: &PgRow, idx: usize) -> CellValue {
        let vref = match row.try_get_raw(idx) {
            Ok(v) => v,
            Err(_) => return CellValue::Null,
        };
        if vref.is_null() {
            return CellValue::Null;
        }
        let tname = vref.type_info().name().to_uppercase();
        if tname == "BYTEA" {
            if let Ok(b) = row.try_get::<Vec<u8>, _>(idx) {
                return CellValue::binary(&b);
            }
        }
        if tname == "JSON" || tname == "JSONB" {
            if let Ok(j) = row.try_get::<serde_json::Value, _>(idx) {
                return CellValue::nested(j);
            }
        }
        if let Ok(v) = row.try_get::<i64, _>(idx) {
            return CellValue::i64(v);
        }
        if let Ok(v) = row.try_get::<i32, _>(idx) {
            return CellValue::i64(v as i64);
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
        if let Ok(v) = row.try_get::<chrono::DateTime<chrono::Utc>, _>(idx) {
            return CellValue::String(v.to_rfc3339());
        }
        if let Ok(v) = row.try_get::<uuid::Uuid, _>(idx) {
            return CellValue::String(v.to_string());
        }
        CellValue::Null
    }
}

#[async_trait]
impl DbDriver for PostgresDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let row = sqlx::query("SELECT version()").fetch_one(&self.pool).await?;
        let v: String = row.try_get(0).unwrap_or_default();
        Ok(Some(v))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT schema_name FROM information_schema.schemata WHERE schema_name NOT LIKE 'pg_%' AND schema_name <> 'information_schema' ORDER BY schema_name",
        )
        .fetch_all(&self.pool)
        .await?;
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
            "SELECT table_name, table_type FROM information_schema.tables WHERE table_schema = $1 ORDER BY table_name",
        )
        .bind(target)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| TableInfo {
                name: r.try_get(0).unwrap_or_default(),
                schema: target.to_string(),
                comment: None,
                row_count_estimate: None,
                table_type: r.try_get(1).ok(),
            })
            .collect())
    }

    async fn get_table_layout(&self, schema: &str, table: &str) -> Result<TableLayout> {
        let target = if schema.is_empty() {
            &self.default_schema
        } else {
            schema
        };
        let rows = sqlx::query(
            "SELECT c.column_name, c.data_type, c.is_nullable, c.column_default,
                    pgd.description,
                    EXISTS(SELECT 1 FROM information_schema.table_constraints tc
                           JOIN information_schema.key_column_usage kcu
                             ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema
                           WHERE tc.constraint_type = 'PRIMARY KEY' AND tc.table_schema = c.table_schema
                             AND tc.table_name = c.table_name AND kcu.column_name = c.column_name) as is_pk
             FROM information_schema.columns c
             LEFT JOIN pg_catalog.pg_statio_all_tables st ON st.schemaname = c.table_schema AND st.relname = c.table_name
             LEFT JOIN pg_catalog.pg_description pgd ON pgd.objoid = st.relid AND pgd.objsubid = c.ordinal_position
             WHERE c.table_schema = $1 AND c.table_name = $2
             ORDER BY c.ordinal_position",
        )
        .bind(target)
        .bind(table)
        .fetch_all(&self.pool)
        .await?;

        let columns: Vec<ColumnDef> = rows
            .into_iter()
            .map(|r| {
                let dtype: String = r.try_get(1).unwrap_or_default();
                let is_bin = dtype.to_uppercase() == "BYTEA";
                ColumnDef {
                    name: r.try_get(0).unwrap_or_default(),
                    data_type: dtype,
                    nullable: r.try_get::<String, _>(2).unwrap_or_default() == "YES",
                    default_value: r.try_get(3).ok(),
                    comment: r.try_get(4).ok(),
                    is_primary_key: r.try_get(5).unwrap_or(false),
                    is_binary: Some(is_bin),
                    extra: None,
                }
            })
            .collect();

        let idx_rows = sqlx::query(
            "SELECT indexname, indexdef FROM pg_indexes WHERE schemaname = $1 AND tablename = $2 ORDER BY indexname",
        )
        .bind(target)
        .bind(table)
        .fetch_all(&self.pool)
        .await?;

        let indexes: Vec<IndexDef> = idx_rows
            .into_iter()
            .map(|r| {
                let name: String = r.try_get(0).unwrap_or_default();
                let def: String = r.try_get(1).unwrap_or_default();
                IndexDef {
                    name,
                    columns: vec![],
                    unique: def.to_uppercase().contains("UNIQUE INDEX"),
                    index_type: Some("BTREE".to_string()),
                    definition: Some(def),
                }
            })
            .collect();

        let col_ddl = columns
            .iter()
            .map(|c| {
                format!(
                    "    \"{}\" {}{}{}",
                    c.name,
                    c.data_type,
                    if c.nullable { "" } else { " NOT NULL" },
                    c.default_value
                        .as_deref()
                        .map(|d| format!(" DEFAULT {}", d))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join(",\n");
        let create_sql = format!("CREATE TABLE \"{}\".\"{}\" (\n{}\n);", target, table, col_ddl);

        Ok(TableLayout {
            schema: target.to_string(),
            table_name: table.to_string(),
            columns,
            indexes,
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
                apply_auto_limit(sql, &DbKind::Postgresql, lim)
            } else {
                sql.trim().trim_end_matches(';').to_string()
            };
            let single = extract_single_table(&final_sql);
            let rows = sqlx::query(&final_sql).fetch_all(&self.pool).await?;
            let total_fetched = rows.len();
            let truncated = !for_export && total_fetched > MAX_DISPLAY_ROWS;

            let col_meta: HashMap<String, ColumnDef> = if let Some((s, t)) = &single {
                let ts = s.as_deref().unwrap_or(schema);
                self.get_table_layout(ts, t)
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
                                is_binary: Some(c.type_info().name().to_uppercase() == "BYTEA"),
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
        match sqlx::query(sql).execute(&mut *tx).await {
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
            format!("\"{}\"", changes.table_name.replace('"', "\"\""))
        } else {
            format!(
                "\"{}\".\"{}\"",
                changes.schema.replace('"', "\"\""),
                changes.table_name.replace('"', "\"\"")
            )
        };
        let mut affected = 0i64;
        for del in &changes.deletes {
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "\"{}\" = {}",
                        pk.replace('"', "\"\""),
                        del.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            affected += sqlx::query(&format!("DELETE FROM {} WHERE {}", tbl, wh))
                .execute(&mut *tx)
                .await?
                .rows_affected() as i64;
        }
        for upd in &changes.updates {
            if upd.changes.is_empty() {
                continue;
            }
            let sets = upd
                .changes
                .iter()
                .map(|(k, v)| format!("\"{}\" = {}", k.replace('"', "\"\""), super::json_to_sql_literal(v)))
                .collect::<Vec<_>>()
                .join(", ");
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "\"{}\" = {}",
                        pk.replace('"', "\"\""),
                        upd.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            affected += sqlx::query(&format!("UPDATE {} SET {} WHERE {}", tbl, sets, wh))
                .execute(&mut *tx)
                .await?
                .rows_affected() as i64;
        }
        for ins in &changes.inserts {
            if ins.is_empty() {
                continue;
            }
            let cols = ins.keys().map(|k| format!("\"{}\"", k.replace('"', "\"\""))).collect::<Vec<_>>();
            let vals = ins.values().map(super::json_to_sql_literal).collect::<Vec<_>>();
            affected += sqlx::query(&format!(
                "INSERT INTO {} ({}) VALUES ({})",
                tbl,
                cols.join(", "),
                vals.join(", ")
            ))
            .execute(&mut *tx)
            .await?
            .rows_affected() as i64;
        }
        tx.commit().await?;
        Ok(affected)
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        let rows = sqlx::query(&format!("EXPLAIN {}", sql.trim().trim_end_matches(';')))
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| r.try_get::<String, _>(0).ok())
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
