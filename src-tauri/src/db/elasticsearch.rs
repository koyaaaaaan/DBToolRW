use super::{DbDriver, MAX_DISPLAY_ROWS};
use crate::models::{
    BatchExecutionResult, CellValue, ColumnDef, ConnectionProfile, IndexDef, QueryResult,
    RowChangeSet, TableInfo, TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use std::collections::BTreeSet;
use std::time::Instant;

pub struct ElasticsearchDriver {
    client: Client,
    base_url: String,
    username: Option<String>,
    password: Option<String>,
}

impl ElasticsearchDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 9200 } else { profile.port };
        let scheme = profile
            .extra
            .as_ref()
            .and_then(|e| e.get("scheme"))
            .map(|s| s.as_str())
            .unwrap_or("http");
        let base_url = format!("{}://{}:{}", scheme, profile.host, port);
        let client = Client::builder().build()?;
        let drv = Self {
            client,
            base_url,
            username: if profile.username.is_empty() {
                None
            } else {
                Some(profile.username.clone())
            },
            password: profile.password.clone(),
        };
        let _ = drv.server_version().await?;
        Ok(drv)
    }

    fn auth_req(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(u) = &self.username {
            req.basic_auth(u, self.password.as_deref())
        } else {
            req
        }
    }
}

#[async_trait]
impl DbDriver for ElasticsearchDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        let resp = self
            .auth_req(self.client.get(&self.base_url))
            .send()
            .await?
            .error_for_status()?;
        let json: serde_json::Value = resp.json().await?;
        let ver = json
            .pointer("/version/number")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        Ok(Some(format!("Elasticsearch {}", ver)))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        Ok(vec!["cluster".to_string()])
    }

    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        let url = format!("{}/_cat/indices?format=json", self.base_url);
        let resp = self.auth_req(self.client.get(url)).send().await?.error_for_status()?;
        let arr: Vec<serde_json::Value> = resp.json().await?;
        Ok(arr
            .into_iter()
            .filter_map(|item| {
                let name = item.get("index")?.as_str()?.to_string();
                let docs = item
                    .get("docs.count")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<i64>().ok());
                Some(TableInfo {
                    name,
                    schema: "cluster".to_string(),
                    comment: item.get("health").and_then(|v| v.as_str()).map(|h| format!("health: {}", h)),
                    row_count_estimate: docs,
                    table_type: Some("INDEX".to_string()),
                })
            })
            .collect())
    }

    async fn get_table_layout(&self, _schema: &str, table: &str) -> Result<TableLayout> {
        let url = format!("{}/{}/_mapping", self.base_url, table);
        let resp = self.auth_req(self.client.get(url)).send().await?.error_for_status()?;
        let json: serde_json::Value = resp.json().await?;
        let props = json
            .pointer(&format!("/{}/mappings/properties", table))
            .and_then(|v| v.as_object());
        let mut columns = vec![ColumnDef {
            name: "_id".to_string(),
            data_type: "KEYWORD".to_string(),
            nullable: false,
            is_primary_key: true,
            default_value: None,
            comment: Some("Document ID".to_string()),
            is_binary: Some(false),
            extra: None,
        }];
        if let Some(map) = props {
            for (k, v) in map {
                let dtype = v.get("type").and_then(|t| t.as_str()).unwrap_or("object");
                columns.push(ColumnDef {
                    name: k.clone(),
                    data_type: dtype.to_string(),
                    nullable: true,
                    is_primary_key: false,
                    default_value: None,
                    comment: None,
                    is_binary: Some(dtype == "binary"),
                    extra: None,
                });
            }
        }
        Ok(TableLayout {
            schema: "cluster".to_string(),
            table_name: table.to_string(),
            columns,
            indexes: vec![IndexDef {
                name: table.to_string(),
                columns: vec!["_id".to_string()],
                unique: true,
                index_type: Some("INVERTED".to_string()),
                definition: None,
            }],
            create_sql: serde_json::to_string_pretty(&json).unwrap_or_default(),
        })
    }

    async fn execute_query(
        &self,
        sql: &str,
        _schema: &str,
        _auto_limit: Option<usize>,
        for_export: bool,
    ) -> Result<QueryResult> {
        let start = Instant::now();
        let trimmed = sql.trim();
        let mut lines = trimmed.lines();
        let first = lines.next().unwrap_or("GET /_search");
        let parts: Vec<&str> = first.split_whitespace().collect();
        let (method, path) = if parts.len() >= 2 {
            (parts[0].to_uppercase(), parts[1])
        } else {
            ("GET".to_string(), first)
        };
        let body_str: String = lines.collect::<Vec<_>>().join("\n");
        let url = format!("{}{}", self.base_url, if path.starts_with('/') { path.to_string() } else { format!("/{}", path) });

        let mut req = match method.as_str() {
            "POST" => self.client.post(&url),
            "PUT" => self.client.put(&url),
            "DELETE" => self.client.delete(&url),
            _ => self.client.get(&url),
        };
        req = self.auth_req(req).header("Content-Type", "application/json");
        if !body_str.trim().is_empty() {
            req = req.body(body_str);
        }
        let resp = req.send().await?.error_for_status()?;
        let json: serde_json::Value = resp.json().await?;

        let hits = json
            .pointer("/hits/hits")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| vec![json.clone()]);

        let mut key_set = BTreeSet::new();
        key_set.insert("_id".to_string());
        for h in &hits {
            if let Some(obj) = h.get("_source").and_then(|s| s.as_object()) {
                for k in obj.keys() {
                    key_set.insert(k.clone());
                }
            }
        }
        let col_names: Vec<String> = key_set.into_iter().collect();
        let columns: Vec<ColumnDef> = col_names
            .iter()
            .map(|c| ColumnDef {
                name: c.clone(),
                data_type: "JSON".to_string(),
                nullable: true,
                is_primary_key: c == "_id",
                default_value: None,
                comment: None,
                is_binary: Some(false),
                extra: None,
            })
            .collect();

        let total_fetched = hits.len();
        let truncated = !for_export && total_fetched > MAX_DISPLAY_ROWS;
        let take = if for_export { hits.len() } else { hits.len().min(MAX_DISPLAY_ROWS) };

        let rows: Vec<Vec<CellValue>> = hits
            .iter()
            .take(take)
            .map(|h| {
                col_names
                    .iter()
                    .map(|col| {
                        let val = if col == "_id" {
                            h.get("_id")
                        } else {
                            h.pointer(&format!("/_source/{}", col))
                        };
                        match val {
                            None | Some(serde_json::Value::Null) => CellValue::Null,
                            Some(serde_json::Value::String(s)) => CellValue::String(s.clone()),
                            Some(serde_json::Value::Bool(b)) => CellValue::Bool(*b),
                            Some(serde_json::Value::Number(n)) => CellValue::Number(n.clone()),
                            Some(other) => CellValue::nested(other.clone()),
                        }
                    })
                    .collect()
            })
            .collect();

        Ok(QueryResult {
            query_type: "select".to_string(),
            columns,
            rows,
            total_fetched,
            has_more: truncated,
            truncated_at_1000: truncated,
            affected_rows: 0,
            execution_ms: start.elapsed().as_millis(),
            transaction_id: None,
            message: None,
            source_table: None,
            source_schema: Some("cluster".to_string()),
        })
    }

    async fn execute_batch(&self, _sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        Err(anyhow!("Use _bulk REST endpoint for Elasticsearch batch operations."))
    }

    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("Elasticsearch grid commit requires PUT /_doc/{{id}} REST calls."))
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        Ok(format!("Elasticsearch query preview:\n{}", sql))
    }
}
