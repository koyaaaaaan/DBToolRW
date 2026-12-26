pub mod db;
pub mod models;

use db::{sqlite::SqliteDriver, ActiveSession, DbManager};
use models::{
    AppConfig, BatchExecutionResult, ConnectResponse, ConnectionProfile, EnvCsvFile, QueryResult,
    RowChangeSet, StartupCsvConfigs, TableInfo, TableLayout,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{Manager, State};
use uuid::Uuid;

fn err_str<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn read_app_config(app: &tauri::AppHandle) -> AppConfig {
    // Distributors can place config.json next to executable or in app config dir
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("config.json"));
        }
    }
    if let Ok(cfg_dir) = app.path().app_config_dir() {
        candidates.push(cfg_dir.join("config.json"));
    }
    for p in candidates {
        if p.exists() {
            if let Ok(txt) = std::fs::read_to_string(&p) {
                if let Ok(cfg) = serde_json::from_str::<AppConfig>(&txt) {
                    return cfg;
                }
            }
        }
    }
    AppConfig::default()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CsvCacheEntry {
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
}

type CsvCacheMap = HashMap<String, CsvCacheEntry>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetaKind {
    Table,
    Column,
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes();
    let pbytes = prefix.as_bytes();
    if bytes.len() >= pbytes.len() && bytes[..pbytes.len()].eq_ignore_ascii_case(pbytes) {
        Some(&s[pbytes.len()..])
    } else {
        None
    }
}

fn strip_suffix_ignore_ascii_case<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes();
    let sbytes = suffix.as_bytes();
    if bytes.len() >= sbytes.len() && bytes[bytes.len() - sbytes.len()..].eq_ignore_ascii_case(sbytes) {
        Some(&s[..bytes.len() - sbytes.len()])
    } else {
        None
    }
}

fn parse_meta_filename(file_name: &str) -> Option<(MetaKind, String)> {
    let stem = strip_suffix_ignore_ascii_case(file_name, ".csv")?;
    let (kind, raw_env) = if let Some(rest) = strip_prefix_ignore_ascii_case(stem, "table_") {
        (MetaKind::Table, rest)
    } else if let Some(rest) = strip_prefix_ignore_ascii_case(stem, "column_") {
        (MetaKind::Column, rest)
    } else {
        return None;
    };
    let trimmed = raw_env.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("meta") {
        return None;
    }
    let normalized = if trimmed.eq_ignore_ascii_case("all") {
        "ALL".to_string()
    } else {
        trimmed.to_string()
    };
    Some((kind, normalized))
}

fn resolve_meta_dir(exe_dir: &Path, configured: Option<&str>) -> PathBuf {
    match configured.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => {
            let p = PathBuf::from(s);
            if p.is_absolute() {
                p
            } else {
                exe_dir.join(p)
            }
        }
        None => exe_dir.join("meta"),
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_files_recursive(&p, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

fn parse_csv_rows(text: &str) -> Vec<Vec<String>> {
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut result: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = clean.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    result.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    result.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        result.push(row);
    }
    result
        .into_iter()
        .filter(|r| r.iter().any(|x| !x.trim().is_empty()))
        .collect()
}

fn is_safe_env_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

fn extract_env_names_from_connections(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    let mut raw_names: Vec<String> = Vec::new();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let items: Vec<&serde_json::Value> = match &val {
                serde_json::Value::Array(arr) => arr.iter().collect(),
                obj @ serde_json::Value::Object(_) => vec![obj],
                _ => Vec::new(),
            };
            for item in items {
                if let Some(s) = item.get("envName").and_then(|v| v.as_str()) {
                    raw_names.push(s.to_string());
                }
            }
        }
    } else {
        let rows = parse_csv_rows(trimmed);
        if let Some((headers, body)) = rows.split_first() {
            if let Some(env_idx) = headers
                .iter()
                .position(|h| h.trim().eq_ignore_ascii_case("envName"))
            {
                for r in body {
                    if let Some(s) = r.get(env_idx) {
                        raw_names.push(s.to_string());
                    }
                }
            }
        }
    }

    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for raw in raw_names {
        let name = raw.trim();
        if !is_safe_env_name(name) {
            continue;
        }
        let key = name.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            out.push(name.to_string());
        }
    }
    out
}

fn build_child_url(base: &str, filename: &str) -> Option<String> {
    let normalized = if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    let mut url = url::Url::parse(&normalized).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(filename);
    Some(url.to_string())
}

enum SyncOutcome {
    NotConfigured,
    NotFound,
    Updated { cache_entry: CsvCacheEntry },
    Unchanged { cache_entry: Option<CsvCacheEntry> },
    Error { message: String, fallback_text: Option<String> },
}

async fn sync_csv_from_url(
    client: &reqwest::Client,
    dir: &Path,
    filename: &str,
    url_opt: Option<&str>,
    cached: Option<&CsvCacheEntry>,
    allow_not_found: bool,
) -> SyncOutcome {
    let url = match url_opt.map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => u,
        None => return SyncOutcome::NotConfigured,
    };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return SyncOutcome::Error {
            message: format!("{filename}: invalid URL '{url}'"),
            fallback_text: None,
        };
    }

    let local_path = dir.join(filename);
    let local_exists = local_path.is_file();

    let mut req = client.get(url);
    if local_exists {
        if let Some(entry) = cached {
            if entry.url == url {
                if let Some(etag) = entry.etag.as_deref() {
                    req = req.header(reqwest::header::IF_NONE_MATCH, etag);
                }
                if let Some(lm) = entry.last_modified.as_deref() {
                    req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
                }
            }
        }
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return SyncOutcome::Error {
                message: format!("{filename}: download failed ({e})"),
                fallback_text: None,
            };
        }
    };

    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        return SyncOutcome::Unchanged { cache_entry: None };
    }

    if allow_not_found && resp.status() == reqwest::StatusCode::NOT_FOUND {
        return SyncOutcome::NotFound;
    }

    if !resp.status().is_success() {
        return SyncOutcome::Error {
            message: format!("{filename}: HTTP {}", resp.status()),
            fallback_text: None,
        };
    }

    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let last_modified = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let remote_bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            return SyncOutcome::Error {
                message: format!("{filename}: failed to read response body ({e})"),
                fallback_text: None,
            };
        }
    };

    let new_cache = CsvCacheEntry {
        url: url.to_string(),
        etag,
        last_modified,
    };

    // Do not rewrite local file if contents are byte-for-byte identical
    if local_exists {
        if let Ok(local_bytes) = std::fs::read(&local_path) {
            if local_bytes == remote_bytes.as_ref() {
                let cache_entry = if cached.map(|c| {
                    c.url == new_cache.url
                        && c.etag == new_cache.etag
                        && c.last_modified == new_cache.last_modified
                }) == Some(true)
                {
                    None
                } else {
                    Some(new_cache)
                };
                return SyncOutcome::Unchanged { cache_entry };
            }
        }
    }

    if let Some(parent) = local_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    match std::fs::write(&local_path, &remote_bytes) {
        Ok(()) => SyncOutcome::Updated {
            cache_entry: new_cache,
        },
        Err(e) => SyncOutcome::Error {
            message: format!("{filename}: failed to write {} ({e})", local_path.display()),
            fallback_text: String::from_utf8(remote_bytes.to_vec()).ok(),
        },
    }
}

#[tauri::command]
async fn load_app_config(app: tauri::AppHandle) -> Result<AppConfig, String> {
    Ok(read_app_config(&app))
}

#[tauri::command]
async fn load_startup_csv_configs(app: tauri::AppHandle) -> Result<StartupCsvConfigs, String> {
    let mut configs = StartupCsvConfigs::default();
    let app_cfg = read_app_config(&app);

    let exe_dir = match std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        Some(dir) => dir,
        None => return Ok(configs),
    };
    let meta_dir = resolve_meta_dir(&exe_dir, app_cfg.meta_dir.as_deref());

    let cache_path = app
        .path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("startup_csv_cache.json"));
    let mut cache: CsvCacheMap = cache_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|txt| serde_json::from_str(&txt).ok())
        .unwrap_or_default();
    let mut cache_dirty = false;

    let urls = &app_cfg.startup_csv_urls;
    let conn_url = urls.connections.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let meta_base_url = urls.meta_base_url.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let client = if conn_url.is_some() || meta_base_url.is_some() {
        Some(
            reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(err_str)?,
        )
    } else {
        None
    };

    // 1. Sync connections.csv first so we can discover environment names
    let mut conn_fallback: Option<String> = None;
    if let (Some(client), Some(url)) = (&client, conn_url) {
        let outcome = sync_csv_from_url(
            client,
            &exe_dir,
            "connections.csv",
            Some(url),
            cache.get("connections.csv"),
            false,
        )
        .await;
        match outcome {
            SyncOutcome::NotConfigured | SyncOutcome::NotFound => {}
            SyncOutcome::Updated { cache_entry } => {
                configs.updated_files.push("connections.csv".to_string());
                cache.insert("connections.csv".to_string(), cache_entry);
                cache_dirty = true;
            }
            SyncOutcome::Unchanged { cache_entry } => {
                configs.skipped_files.push("connections.csv".to_string());
                if let Some(entry) = cache_entry {
                    cache.insert("connections.csv".to_string(), entry);
                    cache_dirty = true;
                }
            }
            SyncOutcome::Error {
                message,
                fallback_text,
            } => {
                eprintln!("Startup CSV sync error: {message}");
                configs.errors.push(message);
                conn_fallback = fallback_text;
            }
        }
    }

    configs.connections_csv = conn_fallback.or_else(|| {
        let p = exe_dir.join("connections.csv");
        if p.is_file() {
            match std::fs::read_to_string(&p) {
                Ok(txt) => Some(txt),
                Err(e) => {
                    eprintln!("Failed to read {}: {}", p.display(), e);
                    None
                }
            }
        } else {
            None
        }
    });

    // 2. Sync table_{env}.csv & column_{env}.csv (including "all") from metaBaseUrl
    let mut meta_fallbacks: HashMap<String, (MetaKind, String, String)> = HashMap::new();
    if let (Some(client), Some(base_url)) = (&client, meta_base_url) {
        if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
            configs
                .errors
                .push(format!("metaBaseUrl: invalid URL '{base_url}'"));
        } else {
            let mut env_targets: Vec<String> = vec!["all".to_string()];
            if let Some(ref conn_txt) = configs.connections_csv {
                for env in extract_env_names_from_connections(conn_txt) {
                    if !env.eq_ignore_ascii_case("all")
                        && !env.eq_ignore_ascii_case("meta")
                        && !env_targets.iter().any(|e| e.eq_ignore_ascii_case(&env))
                    {
                        env_targets.push(env);
                    }
                }
            }

            let mut join_set = tokio::task::JoinSet::new();
            for env in env_targets {
                for kind in [MetaKind::Table, MetaKind::Column] {
                    let prefix = match kind {
                        MetaKind::Table => "table_",
                        MetaKind::Column => "column_",
                    };
                    let filename = format!("{prefix}{env}.csv");
                    let Some(file_url) = build_child_url(base_url, &filename) else {
                        configs
                            .errors
                            .push(format!("{filename}: failed to build URL from '{base_url}'"));
                        continue;
                    };
                    let cache_key = format!("meta:{filename}");
                    let cached_entry = cache.get(&cache_key).cloned();
                    let client_clone = client.clone();
                    let meta_dir_clone = meta_dir.clone();
                    let normalized_env = if env.eq_ignore_ascii_case("all") {
                        "ALL".to_string()
                    } else {
                        env.clone()
                    };
                    join_set.spawn(async move {
                        let outcome = sync_csv_from_url(
                            &client_clone,
                            &meta_dir_clone,
                            &filename,
                            Some(&file_url),
                            cached_entry.as_ref(),
                            true,
                        )
                        .await;
                        (kind, normalized_env, filename, cache_key, outcome)
                    });
                }
            }

            while let Some(res) = join_set.join_next().await {
                if let Ok((kind, normalized_env, filename, cache_key, outcome)) = res {
                    match outcome {
                        SyncOutcome::NotConfigured | SyncOutcome::NotFound => {}
                        SyncOutcome::Updated { cache_entry } => {
                            configs.updated_files.push(filename);
                            cache.insert(cache_key, cache_entry);
                            cache_dirty = true;
                        }
                        SyncOutcome::Unchanged { cache_entry } => {
                            configs.skipped_files.push(filename);
                            if let Some(entry) = cache_entry {
                                cache.insert(cache_key, entry);
                                cache_dirty = true;
                            }
                        }
                        SyncOutcome::Error {
                            message,
                            fallback_text,
                        } => {
                            eprintln!("Startup meta CSV sync error: {message}");
                            configs.errors.push(message);
                            if let Some(txt) = fallback_text {
                                meta_fallbacks
                                    .insert(filename.to_lowercase(), (kind, normalized_env, txt));
                            }
                        }
                    }
                }
            }
        }
    }

    if cache_dirty {
        if let Some(ref p) = cache_path {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(&cache) {
                let _ = std::fs::write(p, json);
            }
        }
    }

    // 3. Recursively scan metaDir for table_{env}.csv & column_{env}.csv
    let mut disk_files: Vec<PathBuf> = Vec::new();
    collect_files_recursive(&meta_dir, &mut disk_files);

    let mut fallback_used: Vec<String> = Vec::new();
    for p in disk_files {
        let file_name = match p.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        let Some((kind, env_name)) = parse_meta_filename(&file_name) else {
            continue;
        };
        let lower_key = file_name.to_lowercase();
        let content = if let Some((_, _, fb_txt)) = meta_fallbacks.remove(&lower_key) {
            fallback_used.push(lower_key);
            fb_txt
        } else {
            match std::fs::read_to_string(&p) {
                Ok(txt) => txt,
                Err(e) => {
                    eprintln!("Failed to read {}: {}", p.display(), e);
                    continue;
                }
            }
        };
        let entry = EnvCsvFile {
            env_name,
            file_name,
            content,
        };
        match kind {
            MetaKind::Table => configs.table_meta_files.push(entry),
            MetaKind::Column => configs.column_meta_files.push(entry),
        }
    }

    for (lower_key, (kind, env_name, content)) in meta_fallbacks {
        if fallback_used.contains(&lower_key) {
            continue;
        }
        let prefix = match kind {
            MetaKind::Table => "table_",
            MetaKind::Column => "column_",
        };
        let file_name = format!("{prefix}{env_name}.csv");
        let entry = EnvCsvFile {
            env_name,
            file_name,
            content,
        };
        match kind {
            MetaKind::Table => configs.table_meta_files.push(entry),
            MetaKind::Column => configs.column_meta_files.push(entry),
        }
    }

    let sort_env_files = |files: &mut Vec<EnvCsvFile>| {
        files.sort_by(|a, b| {
            let a_all = a.env_name.eq_ignore_ascii_case("all");
            let b_all = b.env_name.eq_ignore_ascii_case("all");
            b_all
                .cmp(&a_all)
                .then_with(|| a.env_name.to_lowercase().cmp(&b.env_name.to_lowercase()))
                .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
        });
    };
    sort_env_files(&mut configs.table_meta_files);
    sort_env_files(&mut configs.column_meta_files);

    Ok(configs)
}

#[tauri::command]
async fn fetch_url_text(url: String) -> Result<String, String> {
    let client = reqwest::Client::new();
    let resp = client.get(&url).send().await.map_err(err_str)?;
    let resp = resp.error_for_status().map_err(err_str)?;
    resp.text().await.map_err(err_str)
}

#[tauri::command]
async fn create_sqlite_db(path: String) -> Result<String, String> {
    SqliteDriver::create_new_db(&path).map_err(err_str)
}

#[tauri::command]
async fn create_sample_sqlite_db(path: String) -> Result<String, String> {
    SqliteDriver::create_sample_db(&path).map_err(err_str)
}

#[tauri::command]
async fn connect_db(
    profile: ConnectionProfile,
    manager: State<'_, DbManager>,
) -> Result<ConnectResponse, String> {
    let driver = DbManager::connect_driver(&profile).await.map_err(err_str)?;
    let schemas = driver.list_schemas().await.unwrap_or_else(|_| {
        if profile.schema.is_empty() {
            vec!["main".to_string()]
        } else {
            vec![profile.schema.clone()]
        }
    });
    let current_schema = if !profile.schema.is_empty() {
        profile.schema.clone()
    } else {
        schemas.first().cloned().unwrap_or_default()
    };
    let server_version = driver.server_version().await.ok().flatten();
    let session_id = Uuid::new_v4().to_string();
    let env_name = profile.env_name.clone();
    let db_kind = profile.db_kind.clone();
    manager.sessions.lock().await.insert(
        session_id.clone(),
        ActiveSession { profile, driver },
    );
    Ok(ConnectResponse {
        session_id,
        db_kind,
        env_name,
        schemas,
        current_schema,
        server_version,
    })
}

#[tauri::command]
async fn disconnect_db(session_id: String, manager: State<'_, DbManager>) -> Result<(), String> {
    if let Some(session) = manager.sessions.lock().await.remove(&session_id) {
        let _ = session.driver.disconnect().await;
    }
    Ok(())
}

#[tauri::command]
async fn list_tables(
    session_id: String,
    schema: String,
    manager: State<'_, DbManager>,
) -> Result<Vec<TableInfo>, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.list_tables(&schema).await.map_err(err_str)
}

#[tauri::command]
async fn get_table_layout(
    session_id: String,
    schema: String,
    table: String,
    manager: State<'_, DbManager>,
) -> Result<TableLayout, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.get_table_layout(&schema, &table).await.map_err(err_str)
}

#[tauri::command]
async fn execute_query(
    session_id: String,
    sql: String,
    schema: String,
    auto_limit: Option<usize>,
    for_export: bool,
    manager: State<'_, DbManager>,
) -> Result<QueryResult, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.execute_query(&sql, &schema, auto_limit, for_export)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn execute_batch(
    session_id: String,
    sql: String,
    schema: String,
    manager: State<'_, DbManager>,
) -> Result<BatchExecutionResult, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.execute_batch(&sql, &schema).await.map_err(err_str)
}

#[tauri::command]
async fn commit_transaction(
    session_id: String,
    tx_id: String,
    manager: State<'_, DbManager>,
) -> Result<(), String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.commit_transaction(&tx_id).await.map_err(err_str)
}

#[tauri::command]
async fn rollback_transaction(
    session_id: String,
    tx_id: String,
    manager: State<'_, DbManager>,
) -> Result<(), String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.rollback_transaction(&tx_id).await.map_err(err_str)
}

#[tauri::command]
async fn apply_row_changes(
    session_id: String,
    changes: RowChangeSet,
    manager: State<'_, DbManager>,
) -> Result<i64, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.apply_row_changes(changes).await.map_err(err_str)
}

#[tauri::command]
async fn explain_query(
    session_id: String,
    sql: String,
    schema: String,
    manager: State<'_, DbManager>,
) -> Result<String, String> {
    let drv = manager.get_driver(&session_id).await.map_err(err_str)?;
    drv.explain_query(&sql, &schema).await.map_err(err_str)
}

#[tauri::command]
async fn save_binary_file(path: String, base64_data: String) -> Result<(), String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data)
        .map_err(err_str)?;
    std::fs::write(&path, bytes).map_err(err_str)
}

#[tauri::command]
async fn write_bytes_file(path: String, bytes: Vec<u8>) -> Result<(), String> {
    std::fs::write(&path, bytes).map_err(err_str)
}

#[tauri::command]
async fn read_bytes_file(path: String) -> Result<Vec<u8>, String> {
    std::fs::read(&path).map_err(err_str)
}

#[tauri::command]
async fn list_folder_data_files(folder: String) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(&folder).map_err(err_str)?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_lowercase();
                if lower == "csv" || lower == "xlsx" {
                    files.push(p.to_string_lossy().to_string());
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(DbManager::new())
        .invoke_handler(tauri::generate_handler![
            load_app_config,
            load_startup_csv_configs,
            fetch_url_text,
            create_sqlite_db,
            create_sample_sqlite_db,
            connect_db,
            disconnect_db,
            list_tables,
            get_table_layout,
            execute_query,
            execute_batch,
            commit_transaction,
            rollback_transaction,
            apply_row_changes,
            explain_query,
            save_binary_file,
            write_bytes_file,
            read_bytes_file,
            list_folder_data_files,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
