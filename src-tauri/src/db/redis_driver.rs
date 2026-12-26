use super::DbDriver;
use crate::models::{
    BatchExecutionResult, BatchStatementResult, CellValue, ColumnDef, ConnectionProfile, IndexDef,
    QueryResult, RowChangeSet, TableInfo, TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use redis::aio::MultiplexedConnection;
use std::time::Instant;
use tokio::sync::Mutex;

pub struct RedisDriver {
    conn: Mutex<MultiplexedConnection>,
    db_index: i64,
}

impl RedisDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 6379 } else { profile.port };
        let db_idx: i64 = profile.schema.parse().unwrap_or(0);
        let auth = match (profile.username.as_str(), profile.password.as_deref()) {
            ("", Some(pw)) if !pw.is_empty() => format!(":{}@", pw),
            (u, Some(pw)) if !u.is_empty() && !pw.is_empty() => format!("{}:{}@", u, pw),
            _ => String::new(),
        };
        let url = format!("redis://{}{}:{}/{}", auth, profile.host, port, db_idx);
        let client = redis::Client::open(url)?;
        let conn = client.get_multiplexed_async_connection().await?;
        Ok(Self {
            conn: Mutex::new(conn),
            db_index: db_idx,
        })
    }

    fn value_to_cell(v: redis::Value) -> CellValue {
        match v {
            redis::Value::Nil => CellValue::Null,
            redis::Value::Int(i) => CellValue::i64(i),
            redis::Value::BulkString(b) => match String::from_utf8(b.clone()) {
                Ok(s) => {
                    if (s.starts_with('{') && s.ends_with('}'))
                        || (s.starts_with('[') && s.ends_with(']'))
                    {
                        if let Ok(j) = serde_json::from_str::<serde_json::Value>(&s) {
                            return CellValue::nested(j);
                        }
                    }
                    CellValue::String(s)
                }
                Err(_) => CellValue::binary(&b),
            },
            redis::Value::Array(arr) => {
                let items: Vec<serde_json::Value> = arr
                    .into_iter()
                    .map(|x| match x {
                        redis::Value::BulkString(b) => {
                            serde_json::Value::String(String::from_utf8_lossy(&b).to_string())
                        }
                        redis::Value::Int(i) => serde_json::json!(i),
                        redis::Value::SimpleString(s) => serde_json::Value::String(s),
                        other => serde_json::Value::String(format!("{:?}", other)),
                    })
                    .collect();
                CellValue::nested(serde_json::Value::Array(items))
            }
            redis::Value::SimpleString(s) => CellValue::String(s),
            redis::Value::Okay => CellValue::String("OK".to_string()),
            other => CellValue::String(format!("{:?}", other)),
        }
    }
}

#[async_trait]
impl DbDriver for RedisDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let mut conn = self.conn.lock().await;
        let info: String = redis::cmd("INFO")
            .arg("server")
            .query_async(&mut *conn)
            .await?;
        let ver = info
            .lines()
            .find(|l| l.starts_with("redis_version:"))
            .map(|l| l.replace("redis_version:", "Redis "))
            .unwrap_or_else(|| "Redis".to_string());
        Ok(Some(format!("{} (DB {})", ver, self.db_index)))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        Ok((0..16).map(|i| i.to_string()).collect())
    }

    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        let mut conn = self.conn.lock().await;
        let (_, keys): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(0)
            .arg("MATCH")
            .arg("*")
            .arg("COUNT")
            .arg(200)
            .query_async(&mut *conn)
            .await?;
        Ok(keys
            .into_iter()
            .map(|k| TableInfo {
                name: k,
                schema: self.db_index.to_string(),
                comment: None,
                row_count_estimate: Some(1),
                table_type: Some("KEY".to_string()),
            })
            .collect())
    }

    async fn get_table_layout(&self, schema: &str, table: &str) -> Result<TableLayout> {
        let mut conn = self.conn.lock().await;
        let ktype: String = redis::cmd("TYPE")
            .arg(table)
            .query_async(&mut *conn)
            .await
            .unwrap_or_else(|_| "unknown".to_string());
        let ttl: i64 = redis::cmd("TTL")
            .arg(table)
            .query_async(&mut *conn)
            .await
            .unwrap_or(-1);
        Ok(TableLayout {
            schema: schema.to_string(),
            table_name: table.to_string(),
            columns: vec![
                ColumnDef {
                    name: "key".to_string(),
                    data_type: "STRING".to_string(),
                    nullable: false,
                    is_primary_key: true,
                    default_value: None,
                    comment: Some(format!("Redis key ({})", ktype)),
                    is_binary: Some(false),
                    extra: Some(format!("TTL: {}", ttl)),
                },
                ColumnDef {
                    name: "value".to_string(),
                    data_type: ktype.to_uppercase(),
                    nullable: true,
                    is_primary_key: false,
                    default_value: None,
                    comment: None,
                    is_binary: Some(false),
                    extra: None,
                },
            ],
            indexes: vec![IndexDef {
                name: "KEY".to_string(),
                columns: vec!["key".to_string()],
                unique: true,
                index_type: Some("HASH".to_string()),
                definition: None,
            }],
            create_sql: format!("# Redis key: {}\n# TYPE: {}\n# TTL: {}", table, ktype, ttl),
        })
    }

    async fn execute_query(
        &self,
        sql: &str,
        schema: &str,
        _auto_limit: Option<usize>,
        _for_export: bool,
    ) -> Result<QueryResult> {
        let start = Instant::now();
        let tokens: Vec<&str> = sql.split_whitespace().collect();
        if tokens.is_empty() {
            return Err(anyhow!("Empty Redis command"));
        }
        let mut cmd = redis::cmd(tokens[0]);
        for arg in &tokens[1..] {
            cmd.arg(*arg);
        }
        let mut conn = self.conn.lock().await;
        let val: redis::Value = cmd.query_async(&mut *conn).await?;
        Ok(QueryResult {
            query_type: "select".to_string(),
            columns: vec![
                ColumnDef {
                    name: "key_or_command".to_string(),
                    data_type: "TEXT".to_string(),
                    nullable: false,
                    is_primary_key: true,
                    default_value: None,
                    comment: None,
                    is_binary: Some(false),
                    extra: None,
                },
                ColumnDef {
                    name: "value".to_string(),
                    data_type: "REDIS_VALUE".to_string(),
                    nullable: true,
                    is_primary_key: false,
                    default_value: None,
                    comment: None,
                    is_binary: Some(false),
                    extra: None,
                },
            ],
            rows: vec![vec![
                CellValue::String(sql.trim().to_string()),
                Self::value_to_cell(val),
            ]],
            total_fetched: 1,
            has_more: false,
            truncated_at_1000: false,
            affected_rows: 0,
            execution_ms: start.elapsed().as_millis(),
            transaction_id: None,
            message: None,
            source_table: tokens.get(1).map(|s| s.to_string()),
            source_schema: Some(schema.to_string()),
        })
    }

    async fn execute_batch(&self, sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        let mut conn = self.conn.lock().await;
        let mut results = Vec::new();
        let mut has_errors = false;
        let mut total_affected = 0i64;
        for (i, line) in sql.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let t0 = Instant::now();
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let mut cmd = redis::cmd(tokens[0]);
            for a in &tokens[1..] {
                cmd.arg(*a);
            }
            match cmd.query_async::<redis::Value>(&mut *conn).await {
                Ok(v) => {
                    total_affected += 1;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: line.to_string(),
                        status: "executed".to_string(),
                        affected_rows: 1,
                        message: format!("{:?}", v),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
                Err(e) => {
                    has_errors = true;
                    results.push(BatchStatementResult {
                        index: i + 1,
                        sql: line.to_string(),
                        status: "error".to_string(),
                        affected_rows: 0,
                        message: e.to_string(),
                        execution_ms: t0.elapsed().as_millis(),
                    });
                }
            }
        }
        Ok(BatchExecutionResult {
            transaction_id: None,
            results,
            total_affected,
            has_errors,
        })
    }

    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("Use SET / DEL commands directly for Redis."))
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        Ok(format!("Redis command preview: {}", sql))
    }
}
