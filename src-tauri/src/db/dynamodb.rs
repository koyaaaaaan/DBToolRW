use super::{DbDriver, MAX_DISPLAY_ROWS};
use crate::models::{
    BatchExecutionResult, CellValue, ColumnDef, ConnectionProfile, IndexDef, QueryResult,
    RowChangeSet, TableInfo, TableLayout,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::Utc;
use hmac::{Hmac, Mac};
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::Instant;

type HmacSha256 = Hmac<Sha256>;

pub struct DynamodbDriver {
    client: Client,
    endpoint: String,
    region: String,
    access_key: String,
    secret_key: String,
}

impl DynamodbDriver {
    pub async fn connect(profile: &ConnectionProfile) -> Result<Self> {
        let port = if profile.port == 0 { 8000 } else { profile.port };
        let region = if profile.schema.is_empty() {
            "ap-northeast-1".to_string()
        } else {
            profile.schema.clone()
        };
        let scheme = profile
            .extra
            .as_ref()
            .and_then(|e| e.get("scheme"))
            .map(|s| s.as_str())
            .unwrap_or(if profile.host.contains("amazonaws.com") {
                "https"
            } else {
                "http"
            });
        let endpoint = if profile.host.contains("amazonaws.com") {
            format!("{}://{}/", scheme, profile.host)
        } else {
            format!("{}://{}:{}/", scheme, profile.host, port)
        };
        Ok(Self {
            client: Client::new(),
            endpoint,
            region,
            access_key: profile.username.clone(),
            secret_key: profile.password.clone().unwrap_or_default(),
        })
    }

    fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(key).expect("HMAC key");
        mac.update(msg);
        mac.finalize().into_bytes().to_vec()
    }

    async fn call_api(&self, target: &str, body: serde_json::Value) -> Result<serde_json::Value> {
        let payload = serde_json::to_string(&body)?;
        let now = Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let parsed = url::Url::parse(&self.endpoint)?;
        let host = parsed.host_str().unwrap_or("localhost");

        let payload_hash = hex::encode(Sha256::digest(payload.as_bytes()));
        let canonical_headers = format!(
            "content-type:application/x-amz-json-1.0\nhost:{}\nx-amz-date:{}\nx-amz-target:{}\n",
            host, amz_date, target
        );
        let signed_headers = "content-type;host;x-amz-date;x-amz-target";
        let canonical_request = format!(
            "POST\n/\n\n{}\n{}\n{}",
            canonical_headers, signed_headers, payload_hash
        );
        let credential_scope = format!("{}/{}/dynamodb/aws4_request", date_stamp, self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            amz_date,
            credential_scope,
            hex::encode(Sha256::digest(canonical_request.as_bytes()))
        );
        let k_date = Self::hmac_sha256(format!("AWS4{}", self.secret_key).as_bytes(), date_stamp.as_bytes());
        let k_region = Self::hmac_sha256(&k_date, self.region.as_bytes());
        let k_service = Self::hmac_sha256(&k_region, b"dynamodb");
        let k_signing = Self::hmac_sha256(&k_service, b"aws4_request");
        let signature = hex::encode(Self::hmac_sha256(&k_signing, string_to_sign.as_bytes()));
        let auth_header = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key, credential_scope, signed_headers, signature
        );

        let resp = self
            .client
            .post(&self.endpoint)
            .header("Content-Type", "application/x-amz-json-1.0")
            .header("X-Amz-Date", amz_date)
            .header("X-Amz-Target", target)
            .header("Authorization", auth_header)
            .body(payload)
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }

    fn unwrap_attr(v: &serde_json::Value) -> CellValue {
        if let Some(s) = v.get("S").and_then(|x| x.as_str()) {
            CellValue::String(s.to_string())
        } else if let Some(n) = v.get("N").and_then(|x| x.as_str()) {
            if let Ok(i) = n.parse::<i64>() {
                CellValue::i64(i)
            } else {
                CellValue::String(n.to_string())
            }
        } else if let Some(b) = v.get("BOOL").and_then(|x| x.as_bool()) {
            CellValue::Bool(b)
        } else if v.get("NULL").is_some() {
            CellValue::Null
        } else {
            CellValue::nested(v.clone())
        }
    }
}

#[async_trait]
impl DbDriver for DynamodbDriver {
    async fn server_version(&self) -> Result<Option<String>> {
        Ok(Some(format!("DynamoDB ({})", self.region)))
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        Ok(vec![self.region.clone()])
    }

    async fn list_tables(&self, _schema: &str) -> Result<Vec<TableInfo>> {
        let json = self
            .call_api("DynamoDB_20120810.ListTables", serde_json::json!({}))
            .await?;
        let names = json
            .get("TableNames")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(names
            .into_iter()
            .filter_map(|v| {
                Some(TableInfo {
                    name: v.as_str()?.to_string(),
                    schema: self.region.clone(),
                    comment: None,
                    row_count_estimate: None,
                    table_type: Some("TABLE".to_string()),
                })
            })
            .collect())
    }

    async fn get_table_layout(&self, _schema: &str, table: &str) -> Result<TableLayout> {
        let json = self
            .call_api(
                "DynamoDB_20120810.DescribeTable",
                serde_json::json!({ "TableName": table }),
            )
            .await?;
        let key_schema = json
            .pointer("/Table/KeySchema")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let attrs = json
            .pointer("/Table/AttributeDefinitions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let columns: Vec<ColumnDef> = attrs
            .into_iter()
            .map(|a| {
                let name = a.get("AttributeName").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let is_pk = key_schema
                    .iter()
                    .any(|k| k.get("AttributeName").and_then(|v| v.as_str()) == Some(&name));
                ColumnDef {
                    name,
                    data_type: a.get("AttributeType").and_then(|v| v.as_str()).unwrap_or("S").to_string(),
                    nullable: !is_pk,
                    is_primary_key: is_pk,
                    default_value: None,
                    comment: None,
                    is_binary: Some(false),
                    extra: None,
                }
            })
            .collect();
        Ok(TableLayout {
            schema: self.region.clone(),
            table_name: table.to_string(),
            columns,
            indexes: vec![IndexDef {
                name: "KeySchema".to_string(),
                columns: key_schema
                    .iter()
                    .filter_map(|k| k.get("AttributeName").and_then(|v| v.as_str()).map(|s| s.to_string()))
                    .collect(),
                unique: true,
                index_type: Some("PRIMARY".to_string()),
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
        let mut req: serde_json::Value = serde_json::from_str(sql)
            .map_err(|e| anyhow!("DynamoDB expects JSON payload (e.g. {{\"operation\":\"Scan\",\"TableName\":\"users\"}}): {}", e))?;
        let op = req
            .get("operation")
            .and_then(|v| v.as_str())
            .unwrap_or("Scan")
            .to_string();
        if let Some(obj) = req.as_object_mut() {
            obj.remove("operation");
        }
        let target = format!("DynamoDB_20120810.{}", op);
        let json = self.call_api(&target, req).await?;
        let items = json
            .get("Items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut keys = BTreeSet::new();
        for item in &items {
            if let Some(obj) = item.as_object() {
                for k in obj.keys() {
                    keys.insert(k.clone());
                }
            }
        }
        let col_names: Vec<String> = keys.into_iter().collect();
        let columns: Vec<ColumnDef> = col_names
            .iter()
            .map(|c| ColumnDef {
                name: c.clone(),
                data_type: "ATTR".to_string(),
                nullable: true,
                is_primary_key: false,
                default_value: None,
                comment: None,
                is_binary: Some(false),
                extra: None,
            })
            .collect();
        let total_fetched = items.len();
        let truncated = !for_export && total_fetched > MAX_DISPLAY_ROWS;
        let take = if for_export { items.len() } else { items.len().min(MAX_DISPLAY_ROWS) };
        let rows: Vec<Vec<CellValue>> = items
            .iter()
            .take(take)
            .map(|item| {
                col_names
                    .iter()
                    .map(|c| item.get(c).map(Self::unwrap_attr).unwrap_or(CellValue::Null))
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
            source_schema: Some(self.region.clone()),
        })
    }

    async fn execute_batch(&self, _sql: &str, _schema: &str) -> Result<BatchExecutionResult> {
        Err(anyhow!("Use DynamoDB BatchWriteItem JSON operation."))
    }

    async fn commit_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn rollback_transaction(&self, _tx_id: &str) -> Result<()> {
        Ok(())
    }

    async fn apply_row_changes(&self, _changes: RowChangeSet) -> Result<i64> {
        Err(anyhow!("Use PutItem / UpdateItem / DeleteItem for DynamoDB."))
    }

    async fn explain_query(&self, sql: &str, _schema: &str) -> Result<String> {
        Ok(format!("DynamoDB request preview:\n{}", sql))
    }
}
