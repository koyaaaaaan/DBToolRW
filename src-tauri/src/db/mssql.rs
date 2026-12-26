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
use std::time::Instant;
use tiberius::{AuthMethod, Client, Config, Row};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
use uuid::Uuid;

pub struct MssqlDriver {
    client: Mutex<Client<Compat<TcpStream>>>,
    default_schema: String,
    active_tx: Mutex<Option<String>>,
}

impl MssqlDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 1433 } else { profile.port };
        let mut config = Config::new();
        config.host(&profile.host);
        config.port(port);
        config.authentication(AuthMethod::sql_server(
            &profile.username,
            profile.password.as_deref().unwrap_or(""),
        ));
        if let Some(db) = profile.extra.as_ref().and_then(|e| e.get("database")) {
            if !db.is_empty() {
                config.database(db);
            }
        }
        config.trust_cert();

        let tcp = TcpStream::connect(config.get_addr()).await?;
        tcp.set_nodelay(true)?;
        let client = Client::connect(config, tcp.compat_write()).await?;
        Ok(Self {
            client: Mutex::new(client),
            default_schema: if profile.schema.is_empty() {
                "dbo".to_string()
            } else {
                profile.schema.clone()
            },
            active_tx: Mutex::new(None),
        })
    }

    fn row_val(row: &Row, i: usize) -> CellValue {
        if let Ok(Some(v)) = row.try_get::<i64, _>(i) {
            return CellValue::i64(v);
        }
        if let Ok(Some(v)) = row.try_get::<i32, _>(i) {
            return CellValue::i64(v as i64);
        }
        if let Ok(Some(v)) = row.try_get::<f64, _>(i) {
            return CellValue::f64(v);
        }
        if let Ok(Some(v)) = row.try_get::<bool, _>(i) {
            return CellValue::Bool(v);
        }
        if let Ok(Some(v)) = row.try_get::<&str, _>(i) {
            return CellValue::String(v.to_string());
        }
        if let Ok(Some(b)) = row.try_get::<&[u8], _>(i) {
            return CellValue::binary(b);
        }
        CellValue::Null
    }
}

#[async_trait]
impl DbDriver for MssqlDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let mut client = self.client.lock().await;
        let stream = client.query("SELECT @@VERSION", &[]).await?;
        let row = stream.into_row().await?;
        Ok(row.and_then(|r| r.try_get::<&str, _>(0).ok().flatten().map(|s| s.to_string())))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        let mut client = self.client.lock().await;
        let stream = client
            .query("SELECT name FROM sys.schemas ORDER BY name", &[])
            .await?;
        let rows = stream.into_first_result().await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| r.try_get::<&str, _>(0).ok().flatten().map(|s| s.to_string()))
            .collect())
    }

    async fn list_tables(&self, schema: &str) -> Result<Vec<TableInfo>> {
        let target = if schema.is_empty() {
            &self.default_schema
        } else {
            schema
        };
        let mut client = self.client.lock().await;
        let sql = format!(
            "SELECT TABLE_NAME, TABLE_TYPE FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = '{}' ORDER BY TABLE_NAME",
            target.replace('\'', "''")
        );
        let rows = client.query(sql, &[]).await?.into_first_result().await?;
        Ok(rows
            .into_iter()
            .map(|r| TableInfo {
                name: r
                    .try_get::<&str, _>(0)
                    .ok()
                    .flatten()
                    .unwrap_or("")
                    .to_string(),
                schema: target.to_string(),
                comment: None,
                row_count_estimate: None,
                table_type: r.try_get::<&str, _>(1).ok().flatten().map(|s| s.to_string()),
            })
            .collect())
    }

    async fn get_table_layout(&self, schema: &str, table: &str) -> Result<TableLayout> {
        let target = if schema.is_empty() {
            &self.default_schema
        } else {
            schema
        };
        let mut client = self.client.lock().await;
        let sql = format!(
            "SELECT c.COLUMN_NAME, c.DATA_TYPE, c.IS_NULLABLE, c.COLUMN_DEFAULT
             FROM INFORMATION_SCHEMA.COLUMNS c
             WHERE c.TABLE_SCHEMA = '{}' AND c.TABLE_NAME = '{}'
             ORDER BY c.ORDINAL_POSITION",
            target.replace('\'', "''"),
            table.replace('\'', "''")
        );
        let rows = client.query(sql, &[]).await?.into_first_result().await?;
        let columns: Vec<ColumnDef> = rows
            .into_iter()
            .map(|r| {
                let dtype = r
                    .try_get::<&str, _>(1)
                    .ok()
                    .flatten()
                    .unwrap_or("")
                    .to_string();
                let is_bin = dtype.to_uppercase().contains("BINARY")
                    || dtype.to_uppercase() == "IMAGE";
                ColumnDef {
                    name: r
                        .try_get::<&str, _>(0)
                        .ok()
                        .flatten()
                        .unwrap_or("")
                        .to_string(),
                    data_type: dtype,
                    nullable: r.try_get::<&str, _>(2).ok().flatten() == Some("YES"),
                    is_primary_key: false,
                    default_value: r.try_get::<&str, _>(3).ok().flatten().map(|s| s.to_string()),
                    comment: None,
                    is_binary: Some(is_bin),
                    extra: None,
                }
            })
            .collect();

        let create_sql = format!(
            "-- MSSQL Table [{}.{}]\nCREATE TABLE [{}].[{}] (\n{}\n);",
            target,
            table,
            target,
            table,
            columns
                .iter()
                .map(|c| format!(
                    "    [{}] {}{}",
                    c.name,
                    c.data_type,
                    if c.nullable { " NULL" } else { " NOT NULL" }
                ))
                .collect::<Vec<_>>()
                .join(",\n")
        );

        Ok(TableLayout {
            schema: target.to_string(),
            table_name: table.to_string(),
            columns,
            indexes: vec![IndexDef {
                name: "info".to_string(),
                columns: vec![],
                unique: false,
                index_type: None,
                definition: Some("Inspect sys.indexes for full MSSQL index metadata.".to_string()),
            }],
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
        let mut client = self.client.lock().await;

        if qtype == "select" {
            let final_sql = if for_export {
                sql.trim().trim_end_matches(';').to_string()
            } else if let Some(lim) = auto_limit {
                apply_auto_limit(sql, &DbKind::Mssql, lim)
            } else {
                sql.trim().trim_end_matches(';').to_string()
            };
            let single = extract_single_table(&final_sql);
            let rows = client.query(&final_sql, &[]).await?.into_first_result().await?;
            let total_fetched = rows.len();
            let truncated = !for_export && total_fetched > MAX_DISPLAY_ROWS;

            let columns: Vec<ColumnDef> = rows
                .first()
                .map(|r| {
                    r.columns()
                        .iter()
                        .map(|c| ColumnDef {
                            name: c.name().to_string(),
                            data_type: format!("{:?}", c.column_type()),
                            nullable: true,
                            is_primary_key: false,
                            default_value: None,
                            comment: None,
                            is_binary: Some(false),
                            extra: None,
                        })
                        .collect()
                })
                .unwrap_or_default();

            let take = if for_export {
                rows.len()
            } else {
                rows.len().min(MAX_DISPLAY_ROWS)
            };
            let out_rows = rows
                .iter()
                .take(take)
                .map(|r| (0..r.columns().len()).map(|i| Self::row_val(r, i)).collect())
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

        client.execute("BEGIN TRANSACTION;", &[]).await?;
        match client.execute(sql, &[]).await {
            Ok(done) => {
                let id = Uuid::new_v4().to_string();
                let affected = done.total() as i64;
                *self.active_tx.lock().await = Some(id.clone());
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
                let _ = client.execute("ROLLBACK TRANSACTION;", &[]).await;
                Err(anyhow!("{}", e))
            }
        }
    }

    async fn execute_batch(&self, sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        let stmts = split_sql_statements(sql);
        let mut client = self.client.lock().await;
        client.execute("BEGIN TRANSACTION;", &[]).await?;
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
            match client.execute(s, &[]).await {
                Ok(d) => {
                    let n = d.total() as i64;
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
        *self.active_tx.lock().await = Some(id.clone());
        Ok(BatchExecutionResult {
            transaction_id: Some(id),
            results,
            total_affected,
            has_errors,
        })
    }

    async fn commit_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().await;
        if guard.as_deref() != Some(tx_id) {
            return Err(anyhow!("Transaction mismatch"));
        }
        self.client.lock().await.execute("COMMIT TRANSACTION;", &[]).await?;
        *guard = None;
        Ok(())
    }

    async fn rollback_transaction(&self, tx_id: &str) -> Result<()> {
        let mut guard = self.active_tx.lock().await;
        if guard.as_deref() != Some(tx_id) {
            return Err(anyhow!("Transaction mismatch"));
        }
        let _ = self
            .client
            .lock()
            .await
            .execute("ROLLBACK TRANSACTION;", &[])
            .await;
        *guard = None;
        Ok(())
    }

    async fn apply_row_changes(&self, changes: RowChangeSet) -> Result<i64> {
        let mut client = self.client.lock().await;
        let tbl = if changes.schema.is_empty() {
            format!("[{}]", changes.table_name)
        } else {
            format!("[{}].[{}]", changes.schema, changes.table_name)
        };
        let mut affected = 0i64;
        client.execute("BEGIN TRANSACTION;", &[]).await?;
        for del in &changes.deletes {
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "[{}] = {}",
                        pk,
                        del.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            affected += client.execute(format!("DELETE FROM {} WHERE {}", tbl, wh), &[]).await?.total() as i64;
        }
        for upd in &changes.updates {
            if upd.changes.is_empty() {
                continue;
            }
            let sets = upd
                .changes
                .iter()
                .map(|(k, v)| format!("[{}] = {}", k, super::json_to_sql_literal(v)))
                .collect::<Vec<_>>()
                .join(", ");
            let wh = changes
                .primary_keys
                .iter()
                .map(|pk| {
                    format!(
                        "[{}] = {}",
                        pk,
                        upd.pk.get(pk).map(super::json_to_sql_literal).unwrap_or_else(|| "NULL".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            affected += client.execute(format!("UPDATE {} SET {} WHERE {}", tbl, sets, wh), &[]).await?.total() as i64;
        }
        for ins in &changes.inserts {
            let cols = ins.keys().map(|k| format!("[{}]", k)).collect::<Vec<_>>();
            let vals = ins.values().map(super::json_to_sql_literal).collect::<Vec<_>>();
            affected += client
                .execute(
                    format!("INSERT INTO {} ({}) VALUES ({})", tbl, cols.join(", "), vals.join(", ")),
                    &[],
                )
                .await?
                .total() as i64;
        }
        client.execute("COMMIT TRANSACTION;", &[]).await?;
        Ok(affected)
    }

    async fn explain_query(&self, _sql: &str, _schema: &str) -> Result<String> {
        Ok("Use SET SHOWPLAN_TEXT ON before executing the query in MSSQL.".to_string())
    }
}
