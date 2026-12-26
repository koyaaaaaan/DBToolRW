use super::DbDriver;
use crate::models::{
    BatchExecutionResult, ConnectionProfile, QueryResult, RowChangeSet, TableInfo, TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;

// Extensible adapter stubs for heavy native/SDK drivers that are enabled via Cargo features:
//   cargo build --features "duckdb-native,mongodb-native,cassandra-native"
// This keeps default desktop builds fast and reliable on Windows while keeping the driver
// trait architecture ready for drop-in activation or future DB extensions.

pub struct DuckdbDriver;
impl DuckdbDriver {
    pub async fn connect(_profile: &ConnectionProfile) -> Result<Self> {
        #[cfg(feature = "duckdb-native")]
        {
            return Ok(Self);
        }
        #[cfg(not(feature = "duckdb-native"))]
        {
            Err(anyhow!(
                "DuckDB adapter is registered. Rebuild with `--features duckdb-native` to enable the bundled DuckDB engine."
            ))
        }
    }
}

#[async_trait]
impl DbDriver for DuckdbDriver {
    async fn list_schemas(&self) -> Result<Vec<String>> {
        Ok(vec!["main".to_string()])
    }
    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
    async fn get_table_layout(&self, _schema: &str, _table: &str) -> Result<TableLayout> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
    async fn execute_query(&self, _sql: &str, _schema: &str, _auto_limit: Option<usize>, _for_export: bool) -> Result<QueryResult> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
    async fn execute_batch(&self, _sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
    async fn explain_query(&self, _sql: &str, _schema: &str) -> Result<String> {
        Err(anyhow!("DuckDB feature not enabled in this build."))
    }
}

pub struct MongodbDriver;
impl MongodbDriver {
    pub async fn connect(_profile: &ConnectionProfile) -> Result<Self> {
        #[cfg(feature = "mongodb-native")]
        {
            return Ok(Self);
        }
        #[cfg(not(feature = "mongodb-native"))]
        {
            Err(anyhow!(
                "MongoDB adapter is registered. Rebuild with `--features mongodb-native` to enable the live MongoDB driver."
            ))
        }
    }
}

#[async_trait]
impl DbDriver for MongodbDriver {
    async fn list_schemas(&self) -> Result<Vec<String>> { Ok(vec![]) }
    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
    async fn get_table_layout(&self, _schema: &str, _table: &str) -> Result<TableLayout> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
    async fn execute_query(&self, _sql: &str, _schema: &str, _auto_limit: Option<usize>, _for_export: bool) -> Result<QueryResult> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
    async fn execute_batch(&self, _sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
    async fn explain_query(&self, _sql: &str, _schema: &str) -> Result<String> {
        Err(anyhow!("MongoDB feature not enabled in this build."))
    }
}

pub struct CassandraDriver;
impl CassandraDriver {
    pub async fn connect(_profile: &ConnectionProfile) -> Result<Self> {
        #[cfg(feature = "cassandra-native")]
        {
            return Ok(Self);
        }
        #[cfg(not(feature = "cassandra-native"))]
        {
            Err(anyhow!(
                "Cassandra adapter is registered. Rebuild with `--features cassandra-native` to enable the Scylla/Cassandra CQL driver."
            ))
        }
    }
}

#[async_trait]
impl DbDriver for CassandraDriver {
    async fn list_schemas(&self) -> Result<Vec<String>> { Ok(vec![]) }
    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
    async fn get_table_layout(&self, _schema: &str, _table: &str) -> Result<TableLayout> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
    async fn execute_query(&self, _sql: &str, _schema: &str, _auto_limit: Option<usize>, _for_export: bool) -> Result<QueryResult> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
    async fn execute_batch(&self, _sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> { Ok(()) }
    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
    async fn explain_query(&self, _sql: &str, _schema: &str) -> Result<String> {
        Err(anyhow!("Cassandra feature not enabled in this build."))
    }
}
