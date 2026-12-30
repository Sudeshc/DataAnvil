// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::build_tls_connector;
use crate::models::{
    AuthMode, CellValue, ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph,
    SslMode, TableMeta,
};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Lightweight native ClickHouse HTTP/HTTPS client (uses `FORMAT JSONCompact`).
pub struct ClickHouseClient {
    host: String,
    port: u16,
    database: String,
    explicit_database: bool,
    username: String,
    password: String,
    profile: ConnectionProfile,
    use_tls: bool,
}

impl ClickHouseClient {
    pub async fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim().to_string();
        let port = port_override.unwrap_or(profile.port);
        let explicit_database = !profile.database.trim().is_empty()
            && !profile.database.trim().eq_ignore_ascii_case("default");
        let database = if profile.database.trim().is_empty() {
            "default".to_string()
        } else {
            profile.database.trim().to_string()
        };
        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || port == 8443
            || profile.auth.mode == AuthMode::ClientCertMtls
            || !profile.auth.ca_cert_path.trim().is_empty();

        let (username, password) = match profile.auth.mode {
            AuthMode::None => (String::new(), String::new()),
            AuthMode::ApiKey | AuthMode::BearerToken => {
                let tok = if !profile.auth.api_key_or_token.trim().is_empty() {
                    profile.auth.api_key_or_token.trim().to_string()
                } else {
                    profile.password.clone()
                };
                (profile.username.clone(), tok)
            }
            _ => (profile.username.clone(), profile.password.clone()),
        };

        let client = Self {
            host,
            port,
            database,
            explicit_database,
            username,
            password,
            profile: profile.clone(),
            use_tls,
        };

        // Verify connectivity & credentials
        let _ = client.raw_http_query("SELECT version()").await?;
        Ok(client)
    }

    async fn raw_http_query(&self, query: &str) -> Result<String, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let tcp = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect(&addr))
            .await
            .map_err(|_| format!("ClickHouse connection timed out ({})", addr))?
            .map_err(|e| format!("ClickHouse TCP connect failed ({}): {}", addr, e))?;

        let prefix = self.profile.auth.url_path_prefix.trim().trim_end_matches('/');
        let path_prefix = if prefix.is_empty() {
            String::new()
        } else if prefix.starts_with('/') {
            prefix.to_string()
        } else {
            format!("/{}", prefix)
        };
        let mut req = format!(
            "POST {}/?database={} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n",
            path_prefix,
            url_encode_component(&self.database),
            self.host,
            self.port,
            query.len()
        );
        if !self.username.is_empty() {
            req.push_str(&format!("X-ClickHouse-User: {}\r\n", self.username));
        }
        if !self.password.is_empty() {
            req.push_str(&format!("X-ClickHouse-Key: {}\r\n", self.password));
        }
        if !self.username.is_empty() || !self.password.is_empty() {
            use base64::Engine as _;
            let b64 = base64::engine::general_purpose::STANDARD
                .encode(format!("{}:{}", self.username, self.password).as_bytes());
            req.push_str(&format!("Authorization: Basic {}\r\n", b64));
        }
        req.push_str("\r\n");
        req.push_str(query);

        let raw_response = if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let std_tcp = tcp
                .into_std()
                .map_err(|e| format!("TCP conversion error: {}", e))?;
            std_tcp
                .set_nonblocking(false)
                .map_err(|e| format!("TCP blocking error: {}", e))?;
            let _ = std_tcp.set_read_timeout(Some(Duration::from_secs(20)));
            let _ = std_tcp.set_write_timeout(Some(Duration::from_secs(10)));
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, std_tcp)
                .map_err(|e| format!("ClickHouse TLS handshake failed ({}): {}", tls_domain, e))?;
            use std::io::{Read, Write};
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("ClickHouse TLS write error: {}", e))?;
            let mut buf = Vec::new();
            tls.read_to_end(&mut buf)
                .map_err(|e| format!("ClickHouse TLS read error: {}", e))?;
            buf
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .await
                .map_err(|e| format!("ClickHouse write error: {}", e))?;
            let mut buf = Vec::new();
            tokio::time::timeout(Duration::from_secs(20), stream.read_to_end(&mut buf))
                .await
                .map_err(|_| "ClickHouse query timed out".to_string())?
                .map_err(|e| format!("ClickHouse read error: {}", e))?;
            buf
        };

        parse_http_response(&raw_response)
    }

    pub async fn introspect(&self) -> Result<SchemaGraph, String> {
        let ver = self
            .raw_http_query("SELECT version()")
            .await
            .unwrap_or_else(|_| "ClickHouse".into())
            .trim()
            .to_string();

        let databases: Vec<String> = self
            .raw_http_query("SHOW DATABASES FORMAT JSONCompact")
            .await
            .ok()
            .and_then(|j| parse_json_compact(&j, "SHOW DATABASES", 0, None, None).ok())
            .map(|r| {
                r.rows
                    .into_iter()
                    .filter_map(|row| row.first().map(|c| c.display_text()))
                    .filter(|d| !matches!(d.as_str(), "system" | "INFORMATION_SCHEMA" | "information_schema"))
                    .collect()
            })
            .unwrap_or_default();

        let db_where = if self.explicit_database {
            format!("database = '{}'", self.database.replace('\'', "''"))
        } else {
            "database NOT IN ('system', 'INFORMATION_SCHEMA', 'information_schema')".to_string()
        };

        let tbl_sql = format!(
            "SELECT database, name, engine, total_rows, total_bytes, create_table_query \
             FROM system.tables \
             WHERE {} \
             ORDER BY database, name FORMAT JSONCompact",
            db_where
        );
        let tbl_json = self.raw_http_query(&tbl_sql).await?;
        let tbl_res = parse_json_compact(&tbl_json, &tbl_sql, 0, None, None)?;

        let col_sql = format!(
            "SELECT database, table, name, type, is_in_primary_key, default_expression \
             FROM system.columns \
             WHERE {} \
             ORDER BY database, table, position FORMAT JSONCompact",
            db_where
        );
        let col_json = self.raw_http_query(&col_sql).await.unwrap_or_default();
        let col_res = parse_json_compact(&col_json, &col_sql, 0, None, None).ok();

        let mut cols_by_table: std::collections::HashMap<(String, String), Vec<ColumnMeta>> =
            std::collections::HashMap::new();
        if let Some(cr) = col_res {
            for r in cr.rows {
                if r.len() >= 6 {
                    let db_n = r[0].display_text();
                    let tname = r[1].display_text();
                    let dtype = r[3].display_text();
                    let is_nullable = dtype.starts_with("Nullable(");
                    let is_pk = r[4].display_text() == "1" || r[4].display_text() == "true";
                    let def = r[5].display_text();
                    cols_by_table.entry((db_n, tname)).or_default().push(ColumnMeta {
                        name: r[2].display_text(),
                        data_type: dtype,
                        nullable: is_nullable,
                        is_primary_key: is_pk,
                        is_foreign_key: false,
                        default_value: if def.is_empty() { None } else { Some(def) },
                    });
                }
            }
        }

        let mut tables = Vec::new();
        for r in tbl_res.rows {
            if r.len() >= 6 {
                let schema = r[0].display_text();
                let name = r[1].display_text();
                let engine = r[2].display_text();
                let is_view = engine.contains("View");
                let row_est = r[3].as_f64().map(|n| n as i64);
                let size_est = r[4].as_f64().map(|n| n as i64);
                let ddl = r[5].display_text();
                let columns = cols_by_table
                    .remove(&(schema.clone(), name.clone()))
                    .unwrap_or_default();
                tables.push(TableMeta {
                    schema,
                    name,
                    is_view,
                    row_count_estimate: row_est,
                    size_bytes: size_est,
                    columns,
                    ddl: if ddl.is_empty() { None } else { Some(ddl) },
                });
            }
        }

        // Data skipping indexes
        let mut indexes = Vec::new();
        let idx_sql = format!(
            "SELECT database, table, name, type, expr \
             FROM system.data_skipping_indices \
             WHERE {} \
             ORDER BY database, table, name FORMAT JSONCompact",
            db_where
        );
        if let Ok(idx_json) = self.raw_http_query(&idx_sql).await {
            if let Ok(idx_res) = parse_json_compact(&idx_json, &idx_sql, 0, None, None) {
                for r in idx_res.rows {
                    if r.len() >= 5 {
                        indexes.push(IndexMeta {
                            name: r[2].display_text(),
                            table_schema: r[0].display_text(),
                            table_name: r[1].display_text(),
                            columns: vec![r[4].display_text()],
                            is_primary: false,
                            is_unique: false,
                            method: r[3].display_text(),
                            definition: format!(
                                "INDEX {} {} TYPE {}",
                                r[2].display_text(),
                                r[4].display_text(),
                                r[3].display_text()
                            ),
                        });
                    }
                }
            }
        }

        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: format!("ClickHouse {}", ver),
            schemas: databases.clone(),
            catalog_schemas: Default::default(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
    }

    pub async fn execute_query(
        &self,
        sql: &str,
        source_schema: Option<String>,
        source_table: Option<String>,
    ) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = sql.trim().trim_end_matches(';');
        let up = trimmed.to_uppercase();
        let wants_rows = up.starts_with("SELECT")
            || up.starts_with("SHOW")
            || up.starts_with("DESCRIBE")
            || up.starts_with("DESC ")
            || up.starts_with("EXPLAIN")
            || up.starts_with("WITH");

        if wants_rows && !up.contains(" FORMAT ") {
            let formatted = format!("{} FORMAT JSONCompact", trimmed);
            let body = self.raw_http_query(&formatted).await?;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            parse_json_compact(&body, sql, elapsed_ms, source_schema, source_table)
        } else {
            let body = self.raw_http_query(trimmed).await?;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            if body.trim().is_empty() {
                Ok(QueryResult {
                    columns: vec!["status".into()],
                    rows: vec![vec![CellValue::Text("OK".into())]],
                    elapsed_ms,
                    message: "ClickHouse statement completed.".into(),
                    sql: sql.to_string(),
                    source_schema: None,
                    source_table: None,
                })
            } else {
                let rows: Vec<Vec<CellValue>> = body
                    .lines()
                    .map(|l| vec![CellValue::Text(l.to_string())])
                    .collect();
                let message = format!("{} row(s) returned", rows.len());
                Ok(QueryResult {
                    columns: vec!["result".into()],
                    rows,
                    elapsed_ms,
                    message,
                    sql: sql.to_string(),
                    source_schema: None,
                    source_table: None,
                })
            }
        }
    }
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn decode_chunked_body(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < raw.len() {
        let Some(crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_str = String::from_utf8_lossy(&raw[pos..pos + crlf]);
        let size_hex = len_str.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        pos += crlf + 2;
        if chunk_len == 0 || pos + chunk_len > raw.len() {
            break;
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len + 2;
    }
    out
}

fn parse_http_response(raw: &[u8]) -> Result<String, String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "Malformed ClickHouse HTTP response.".to_string())?;
    let header_str = String::from_utf8_lossy(&raw[..sep]);
    let body_bytes = &raw[sep + 4..];

    let status_line = header_str.lines().next().unwrap_or("");
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);

    let is_chunked = header_str
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)
    } else {
        body_bytes.to_vec()
    };
    let text = String::from_utf8_lossy(&decoded).to_string();

    if (200..300).contains(&status_code) {
        Ok(text)
    } else {
        Err(format!("ClickHouse HTTP {}: {}", status_code, text.trim()))
    }
}

pub fn parse_json_compact(
    body: &str,
    sql: &str,
    elapsed_ms: u64,
    source_schema: Option<String>,
    source_table: Option<String>,
) -> Result<QueryResult, String> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| format!("Failed to parse ClickHouse JSONCompact: {}", e))?;

    let meta = parsed
        .get("meta")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let columns: Vec<String> = meta
        .iter()
        .map(|m| {
            m.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();

    let data = parsed
        .get("data")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let rows: Vec<Vec<CellValue>> = data
        .into_iter()
        .map(|row_val| {
            row_val
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|cell| match cell {
                    Value::Null => CellValue::Null,
                    Value::Bool(b) => CellValue::Bool(b),
                    Value::Number(n) => {
                        if let Some(i) = n.as_i64() {
                            CellValue::Int(i)
                        } else if let Some(f) = n.as_f64() {
                            CellValue::Float(f)
                        } else {
                            CellValue::Text(n.to_string())
                        }
                    }
                    Value::String(s) => CellValue::Text(s),
                    other => CellValue::Text(other.to_string()),
                })
                .collect()
        })
        .collect();

    let message = format!("{} row(s) returned", rows.len());
    Ok(QueryResult {
        columns,
        rows,
        elapsed_ms,
        message,
        sql: sql.to_string(),
        source_schema,
        source_table,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clickhouse_json_compact_result() {
        let sample = r#"{
            "meta": [
                {"name": "event_id", "type": "UInt64"},
                {"name": "service", "type": "String"},
                {"name": "latency_ms", "type": "Float64"}
            ],
            "data": [
                [101, "checkout", 12.5],
                [102, "search", null]
            ]
        }"#;
        let res = parse_json_compact(sample, "SELECT * FROM events", 4, None, Some("events".into()))
            .expect("parse json compact");
        assert_eq!(res.columns, vec!["event_id", "service", "latency_ms"]);
        assert_eq!(res.rows.len(), 2);
        assert_eq!(res.rows[0][1].display_text(), "checkout");
        assert!(matches!(res.rows[1][2], CellValue::Null));
    }
}
