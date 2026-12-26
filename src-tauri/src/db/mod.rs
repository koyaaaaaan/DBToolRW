pub mod dynamodb;
pub mod elasticsearch;
pub mod ext_adapters;
pub mod mssql;
pub mod redis_driver;
pub mod sqlite;
pub mod sqlx_mysql;
pub mod sqlx_postgres;

use crate::models::{
    BatchExecutionResult, ConnectionProfile, DbKind, QueryResult, RowChangeSet, TableInfo,
    TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub const MAX_DISPLAY_ROWS: usize = 1000;

#[async_trait]
pub trait DbDriver: Send + Sync {
    async fn server_version(&self) -> Result<Option<String>> {
        Ok(None)
    }
    async fn list_schemas(&self) -> Result<Vec<String>>;
    async fn list_tables(&self, schema: &str) -> Result<Vec<TableInfo>>;
    async fn get_table_layout(&self, schema: &str, table: &str) -> Result<TableLayout>;
    async fn execute_query(
        &self,
        sql: &str,
        schema: &str,
        auto_limit: Option<usize>,
        for_export: bool,
    ) -> Result<QueryResult>;
    async fn execute_batch(&self, sql: &str, schema: &str) -> Result<BatchExecutionResult>;
    async fn commit_transaction(&self, tx_id: &str) -> Result<()>;
    async fn rollback_transaction(&self, tx_id: &str) -> Result<()>;
    async fn apply_row_changes(&self, changes: RowChangeSet) -> Result<i64>;
    async fn explain_query(&self, sql: &str, schema: &str) -> Result<String>;
    async fn disconnect(&self) -> Result<()> {
        Ok(())
    }
}

pub struct ActiveSession {
    pub profile: ConnectionProfile,
    pub driver: Arc<dyn DbDriver>,
}

#[derive(Default)]
pub struct DbManager {
    pub sessions: Mutex<HashMap<String, ActiveSession>>,
}

impl DbManager {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub async fn connect_driver(profile: &ConnectionProfile) -> Result<Arc<dyn DbDriver>> {
        match profile.db_kind {
            DbKind::Sqlite => Ok(Arc::new(sqlite::SqliteDriver::connect(profile)?)),
            DbKind::Mysql | DbKind::Mariadb => {
                Ok(Arc::new(sqlx_mysql::MysqlDriver::connect(profile).await?))
            }
            DbKind::Postgresql => {
                Ok(Arc::new(sqlx_postgres::PostgresDriver::connect(profile).await?))
            }
            DbKind::Mssql => Ok(Arc::new(mssql::MssqlDriver::connect(profile).await?)),
            DbKind::Redis => Ok(Arc::new(redis_driver::RedisDriver::connect(profile).await?)),
            DbKind::Elasticsearch => Ok(Arc::new(
                elasticsearch::ElasticsearchDriver::connect(profile).await?,
            )),
            DbKind::Dynamodb => Ok(Arc::new(dynamodb::DynamodbDriver::connect(profile).await?)),
            DbKind::Duckdb => Ok(Arc::new(ext_adapters::DuckdbDriver::connect(profile).await?)),
            DbKind::Mongodb => Ok(Arc::new(ext_adapters::MongodbDriver::connect(profile).await?)),
            DbKind::Cassandra => Ok(Arc::new(
                ext_adapters::CassandraDriver::connect(profile).await?,
            )),
        }
    }

    pub async fn get_driver(&self, session_id: &str) -> Result<Arc<dyn DbDriver>> {
        let map = self.sessions.lock().await;
        map.get(session_id)
            .map(|s| s.driver.clone())
            .ok_or_else(|| anyhow!("Session not found: {}", session_id))
    }
}

/// Strip leading comments and whitespace to inspect the SQL verb.
pub fn strip_leading_comments(sql: &str) -> &str {
    let mut s = sql.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix("--") {
            if let Some(pos) = rest.find('\n') {
                s = rest[pos + 1..].trim_start();
                continue;
            }
            return "";
        }
        if let Some(rest) = s.strip_prefix("/*") {
            if let Some(pos) = rest.find("*/") {
                s = rest[pos + 2..].trim_start();
                continue;
            }
            return "";
        }
        break;
    }
    s
}

pub fn detect_query_type(sql: &str) -> &'static str {
    let cleaned = strip_leading_comments(sql).to_uppercase();
    if cleaned.starts_with("SELECT")
        || cleaned.starts_with("WITH")
        || cleaned.starts_with("SHOW")
        || cleaned.starts_with("DESCRIBE")
        || cleaned.starts_with("DESC ")
        || cleaned.starts_with("PRAGMA")
        || cleaned.starts_with("EXPLAIN")
        || cleaned.starts_with("VALUES")
    {
        "select"
    } else if cleaned.starts_with("INSERT")
        || cleaned.starts_with("UPDATE")
        || cleaned.starts_with("DELETE")
        || cleaned.starts_with("REPLACE")
        || cleaned.starts_with("MERGE")
    {
        "dml"
    } else if cleaned.starts_with("CREATE")
        || cleaned.starts_with("ALTER")
        || cleaned.starts_with("DROP")
        || cleaned.starts_with("TRUNCATE")
    {
        "ddl"
    } else {
        "other"
    }
}

pub fn is_select_like(sql: &str) -> bool {
    detect_query_type(sql) == "select"
}

/// Split SQL script on `;` outside of single/double/backtick quotes and comments.
pub fn split_sql_statements(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = script.chars().collect();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            buf.push(c);
            if c == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            buf.push(c);
            if c == '*' && next == Some('/') {
                buf.push('/');
                i += 2;
                in_block_comment = false;
                continue;
            }
            i += 1;
            continue;
        }
        if !in_single && !in_double && !in_backtick {
            if c == '-' && next == Some('-') {
                buf.push('-');
                buf.push('-');
                i += 2;
                in_line_comment = true;
                continue;
            }
            if c == '/' && next == Some('*') {
                buf.push('/');
                buf.push('*');
                i += 2;
                in_block_comment = true;
                continue;
            }
            if c == ';' {
                let stmt = buf.trim().to_string();
                if !stmt.is_empty() && !strip_leading_comments(&stmt).is_empty() {
                    out.push(stmt);
                }
                buf.clear();
                i += 1;
                continue;
            }
        }
        if c == '\'' && !in_double && !in_backtick {
            if in_single && next == Some('\'') {
                buf.push(c);
                buf.push('\'');
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if c == '"' && !in_single && !in_backtick {
            in_double = !in_double;
        } else if c == '`' && !in_single && !in_double {
            in_backtick = !in_backtick;
        }
        buf.push(c);
        i += 1;
    }

    let tail = buf.trim().to_string();
    if !tail.is_empty() && !strip_leading_comments(&tail).is_empty() {
        out.push(tail);
    }
    out
}

/// Automatically append LIMIT N if a SELECT query lacks an explicit LIMIT / TOP / FETCH clause.
pub fn apply_auto_limit(sql: &str, db_kind: &DbKind, limit: usize) -> String {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    let cleaned = strip_leading_comments(trimmed).to_uppercase();
    if !cleaned.starts_with("SELECT") {
        return trimmed.to_string();
    }
    static RE_LIMIT: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)\bLIMIT\s+\d+").unwrap());
    static RE_TOP: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)^SELECT\s+(DISTINCT\s+)?TOP\s+").unwrap());
    static RE_FETCH: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)\bFETCH\s+(FIRST|NEXT)\s+\d+").unwrap());

    if RE_LIMIT.is_match(trimmed) || RE_TOP.is_match(trimmed) || RE_FETCH.is_match(trimmed) {
        return trimmed.to_string();
    }
    match db_kind {
        DbKind::Mssql => {
            if cleaned.starts_with("SELECT DISTINCT ") {
                format!("SELECT DISTINCT TOP {} {}", limit, &trimmed[16..])
            } else {
                format!("SELECT TOP {} {}", limit, &trimmed[7..])
            }
        }
        _ => format!("{} LIMIT {}", trimmed, limit),
    }
}

/// Try to extract single table name from simple SELECT queries.
pub fn extract_single_table(sql: &str) -> Option<(Option<String>, String)> {
    static RE_FROM: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r#"(?is)\bFROM\s+(?:([`"'\[\]a-zA-Z0-9_]+)\s*\.\s*)?([`"'\[\]a-zA-Z0-9_]+)"#)
            .unwrap()
    });
    static RE_JOIN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bJOIN\b").unwrap());
    if RE_JOIN.is_match(sql) {
        return None;
    }
    let caps = RE_FROM.captures(sql)?;
    let strip = |s: &str| s.trim_matches(|c| c == '"' || c == '`' || c == '\'' || c == '[' || c == ']').to_string();
    let schema = caps.get(1).map(|m| strip(m.as_str()));
    let table = strip(caps.get(2)?.as_str());
    Some((schema, table))
}

pub fn json_to_sql_literal(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "NULL".to_string(),
        serde_json::Value::Bool(b) => {
            if *b {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}
