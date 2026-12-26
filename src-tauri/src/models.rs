use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum DbKind {
    Mysql,
    Mariadb,
    Sqlite,
    Postgresql,
    Mssql,
    Duckdb,
    Mongodb,
    Cassandra,
    Redis,
    Elasticsearch,
    Dynamodb,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StartupCsvUrls {
    #[serde(default)]
    pub connections: Option<String>,
    #[serde(default)]
    pub meta_base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub default_language: String,
    pub app_title: String,
    pub default_row_limit: usize,
    pub max_display_rows: usize,
    pub allow_connection_file_download: bool,
    pub theme: String,
    pub meta_dir: Option<String>,
    pub startup_csv_urls: StartupCsvUrls,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_language: "ja".to_string(),
            app_title: "DBToolRW".to_string(),
            default_row_limit: 100,
            max_display_rows: 1000,
            allow_connection_file_download: true,
            theme: "dark".to_string(),
            meta_dir: Some("meta".to_string()),
            startup_csv_urls: StartupCsvUrls::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvCsvFile {
    pub env_name: String,
    pub file_name: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StartupCsvConfigs {
    pub connections_csv: Option<String>,
    #[serde(default)]
    pub table_meta_files: Vec<EnvCsvFile>,
    #[serde(default)]
    pub column_meta_files: Vec<EnvCsvFile>,
    #[serde(default)]
    pub updated_files: Vec<String>,
    #[serde(default)]
    pub skipped_files: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionProfile {
    pub id: String,
    pub env_name: String,
    pub db_kind: DbKind,
    pub host: String,
    pub port: u16,
    pub schema: String,
    pub username: String,
    pub password: Option<String>,
    pub file_path: Option<String>,
    pub extra: Option<HashMap<String, String>>,
    pub source: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableInfo {
    pub name: String,
    pub schema: String,
    pub comment: Option<String>,
    pub row_count_estimate: Option<i64>,
    pub table_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDef {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub default_value: Option<String>,
    pub comment: Option<String>,
    pub is_binary: Option<bool>,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexDef {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub index_type: Option<String>,
    pub definition: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableLayout {
    pub schema: String,
    pub table_name: String,
    pub columns: Vec<ColumnDef>,
    pub indexes: Vec<IndexDef>,
    pub create_sql: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CellValue {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    Binary {
        #[serde(rename = "__type")]
        kind: String, // "binary"
        size: usize,
        preview: String,
        base64: Option<String>,
    },
    Nested {
        #[serde(rename = "__type")]
        kind: String, // "nested"
        json: serde_json::Value,
    },
    String(String),
}

impl CellValue {
    pub fn binary(bytes: &[u8]) -> Self {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let preview = bytes
            .iter()
            .take(8)
            .map(|b| format!("{:02X}", b))
            .collect::<Vec<_>>()
            .join(" ");
        CellValue::Binary {
            kind: "binary".to_string(),
            size: bytes.len(),
            preview,
            base64: Some(b64),
        }
    }

    pub fn nested(val: serde_json::Value) -> Self {
        CellValue::Nested {
            kind: "nested".to_string(),
            json: val,
        }
    }

    pub fn i64(v: i64) -> Self {
        CellValue::Number(serde_json::Number::from(v))
    }

    pub fn f64(v: f64) -> Self {
        serde_json::Number::from_f64(v)
            .map(CellValue::Number)
            .unwrap_or(CellValue::Null)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub query_type: String, // "select" | "dml" | "ddl" | "other"
    pub columns: Vec<ColumnDef>,
    pub rows: Vec<Vec<CellValue>>,
    pub total_fetched: usize,
    pub has_more: bool,
    pub truncated_at_1000: bool,
    pub affected_rows: i64,
    pub execution_ms: u128,
    pub transaction_id: Option<String>,
    pub message: Option<String>,
    pub source_table: Option<String>,
    pub source_schema: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchStatementResult {
    pub index: usize,
    pub sql: String,
    pub status: String, // "executed" | "skipped_select" | "error"
    pub affected_rows: i64,
    pub message: String,
    pub execution_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExecutionResult {
    pub transaction_id: Option<String>,
    pub results: Vec<BatchStatementResult>,
    pub total_affected: i64,
    pub has_errors: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowUpdateItem {
    pub pk: HashMap<String, serde_json::Value>,
    pub changes: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowDeleteItem {
    pub pk: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowChangeSet {
    pub schema: String,
    pub table_name: String,
    pub primary_keys: Vec<String>,
    pub columns: Vec<String>,
    pub inserts: Vec<HashMap<String, serde_json::Value>>,
    pub updates: Vec<RowUpdateItem>,
    pub deletes: Vec<RowDeleteItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectResponse {
    pub session_id: String,
    pub db_kind: DbKind,
    pub env_name: String,
    pub schemas: Vec<String>,
    pub current_schema: String,
    pub server_version: Option<String>,
}
